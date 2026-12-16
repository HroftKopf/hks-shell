//! Bounded case-insensitive clipboard search. Large clips keep a small
//! probabilistic index, never a second full copy. Every candidate is verified
//! against exact scalar-wise lowercase text, including block boundaries.

use super::ClipText;
use memchr::memmem::Finder;

const MAX_CACHED_BYTES: usize = 256 * 1024;
const BLOCK_BYTES: usize = 8 * 1024;
const SIGNATURE_WORDS: usize = 64;

pub(super) enum SearchText {
    Original,
    Ascii,
    Lowercase(String),
    Indexed(Box<LargeIndex>),
}

impl SearchText {
    pub(super) fn new(text: &str) -> Self {
        if text.is_ascii() {
            return if text.bytes().any(|b| b.is_ascii_uppercase()) {
                Self::Ascii
            } else {
                Self::Original
            };
        }
        let mut lower = lowercase(text);
        if lower == text {
            Self::Original
        } else if lower.len() <= MAX_CACHED_BYTES {
            lower.shrink_to_fit();
            Self::Lowercase(lower)
        } else {
            Self::Indexed(Box::new(LargeIndex::new(text, &lower)))
        }
    }

    #[cfg(test)]
    pub(super) fn heap_bytes(&self) -> usize {
        match self {
            Self::Lowercase(text) => text.capacity(),
            Self::Indexed(index) => {
                std::mem::size_of::<LargeIndex>() + std::mem::size_of_val(&*index.blocks)
            }
            _ => 0,
        }
    }
}

/// Locale-independent scalar lowercase, not full Unicode case folding.
pub(super) fn lowercase(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).collect()
}

// A compact two-hash Bloom signature for byte grams of length one to four.
// Collisions can only cause extra verification, never exclude real matches.
struct Signature([u64; SIGNATURE_WORDS]);

impl Signature {
    fn new() -> Self {
        Self([0; SIGNATURE_WORDS])
    }

    fn bits(gram: &[u8]) -> [usize; 2] {
        let key = gram
            .iter()
            .fold(1u32, |key, &byte| (key << 8) | u32::from(byte));
        let key = key ^ (gram.len() as u32).wrapping_mul(0x9e3779b9);
        let hash = key.wrapping_mul(0x9e3779b1);
        let hash = (hash ^ (hash >> 16)).wrapping_mul(0x85ebca6b);
        let hash = hash ^ (hash >> 13);
        let mask = SIGNATURE_WORDS * 64 - 1;
        [hash as usize & mask, (hash >> 12) as usize & mask]
    }

    fn insert(&mut self, gram: &[u8]) {
        for bit in Self::bits(gram) {
            self.0[bit / 64] |= 1u64 << (bit % 64);
        }
    }

    fn contains(&self, gram: &[u8]) -> bool {
        Self::bits(gram)
            .into_iter()
            .all(|bit| self.0[bit / 64] & (1u64 << (bit % 64)) != 0)
    }

    fn from_bytes(bytes: &[u8]) -> Self {
        let mut result = Self::new();
        for width in 1..=4 {
            for gram in bytes.windows(width) {
                result.insert(gram);
            }
        }
        result
    }

    fn union(&mut self, other: &Self) {
        for (word, other) in self.0.iter_mut().zip(other.0) {
            *word |= other;
        }
    }

    fn may_contain(&self, needle: &[u8]) -> bool {
        if needle.len() <= 4 {
            self.contains(needle)
        } else {
            needle.windows(4).all(|gram| self.contains(gram))
        }
    }
}

struct Block {
    source_start: usize,
    source_end: usize,
    lower_start: usize,
    lower_end: usize,
    signature: Signature,
}

pub(super) struct LargeIndex {
    blocks: Box<[Block]>,
    signature: Signature,
    lower_len: usize,
}

impl LargeIndex {
    fn new(text: &str, lower: &str) -> Self {
        let mut blocks = Vec::new();
        let mut signature = Signature::new();
        let (mut source_start, mut lower_start) = (0, 0);
        while source_start < text.len() {
            let mut source_end = (source_start + BLOCK_BYTES).min(text.len());
            while !text.is_char_boundary(source_end) {
                source_end -= 1;
            }
            let lower_end = lower_start
                + text[source_start..source_end]
                    .chars()
                    .flat_map(char::to_lowercase)
                    .map(char::len_utf8)
                    .sum::<usize>();
            // Three bytes of lookahead retain grams starting at a block edge.
            // These are byte slices, so the lookahead need not be a UTF-8 boundary.
            let lookahead = (lower_end + 3).min(lower.len());
            let block_signature = Signature::from_bytes(&lower.as_bytes()[lower_start..lookahead]);
            signature.union(&block_signature);
            blocks.push(Block {
                source_start,
                source_end,
                lower_start,
                lower_end,
                signature: block_signature,
            });
            source_start = source_end;
            lower_start = lower_end;
        }
        debug_assert_eq!(lower_start, lower.len());
        Self {
            blocks: blocks.into_boxed_slice(),
            signature,
            lower_len: lower.len(),
        }
    }

    fn find(
        &self,
        text: &str,
        needle: &[u8],
        finder: &Finder<'_>,
        scratch: &mut String,
        cancelled: &impl Fn() -> bool,
    ) -> Option<usize> {
        if needle.len() > self.lower_len || !self.signature.may_contain(needle) {
            return None;
        }
        let prefix = &needle[..needle.len().min(4)];
        for block in &self.blocks {
            if cancelled() {
                return None;
            }
            if !block.signature.contains(prefix) {
                continue;
            }
            // Verify every possible start in this block, including a match
            // extending into subsequent blocks. Normalize only the candidate
            // region, preserving the original lowercase-byte ranking offset.
            let target = block
                .lower_end
                .saturating_add(needle.len() - 1)
                .min(self.lower_len);
            let last = self.blocks.partition_point(|b| b.lower_end < target);
            scratch.clear();
            scratch.extend(
                text[block.source_start..self.blocks[last].source_end]
                    .chars()
                    .flat_map(char::to_lowercase),
            );
            if let Some(pos) = finder.find(scratch.as_bytes())
                && pos < block.lower_end - block.lower_start
            {
                return Some(block.lower_start + pos);
            }
        }
        None
    }
}

/// Reuse one searcher and scratch space for all entries in a query.
#[cfg(test)]
pub(super) fn matcher(lower: &str) -> impl FnMut(&ClipText) -> Option<usize> + '_ {
    cancellable_matcher(lower, || false)
}

pub(super) fn cancellable_matcher<'a>(
    lower: &'a str,
    cancelled: impl Fn() -> bool + 'a,
) -> impl FnMut(&ClipText) -> Option<usize> + 'a {
    let finder = Finder::new(lower);
    let len = lower.len();
    let width = BLOCK_BYTES.max(len.saturating_mul(2));
    let mut scratch = Vec::new();
    let mut unicode = String::new();
    move |entry| {
        if cancelled() {
            return None;
        }
        if len == 0 {
            return Some(0);
        }
        match &entry.search {
            SearchText::Original => return finder.find(entry.text.as_bytes()),
            SearchText::Lowercase(text) => return finder.find(text.as_bytes()),
            SearchText::Indexed(index) => {
                return index.find(
                    &entry.text,
                    lower.as_bytes(),
                    &finder,
                    &mut unicode,
                    &cancelled,
                );
            }
            SearchText::Ascii => {}
        }
        let mut text = entry.text.as_bytes();
        let mut offset = 0;
        scratch.clear();
        while !text.is_empty() {
            if cancelled() {
                return None;
            }
            let (block, rest) = text.split_at(text.len().min(width));
            scratch.extend(block.iter().map(u8::to_ascii_lowercase));
            if let Some(pos) = finder.find(&scratch) {
                return Some(offset + pos);
            }
            let discard = scratch.len().saturating_sub(len - 1);
            scratch.copy_within(discard.., 0);
            scratch.truncate(scratch.len() - discard);
            offset += discard;
            text = rest;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clipboard::clip;

    #[test]
    fn large_index_preserves_exact_offsets_and_cross_block_matches() {
        let text = format!(
            "{}İЯabcXbcd{}{}TAIL-ЁЖ",
            "x".repeat(BLOCK_BYTES - 1),
            "Ж".repeat(160 * 1024),
            "AbЙ".repeat(4000)
        );
        let entry = clip(text.clone());
        assert!(matches!(&entry.search, SearchText::Indexed(_)));
        assert!(entry.search.heap_bytes() <= MAX_CACHED_BYTES);
        let normalized = lowercase(&text);
        for query in [
            "",
            "xİЯ",
            "i",
            "i\u{307}",
            "Яa",
            "abcd",
            "TAIL-ёж",
            "Ж",
            "нет совпадения",
            &"abЙ".repeat(3000),
        ] {
            let needle = lowercase(query);
            assert_eq!(
                matcher(&needle)(&entry),
                normalized.find(&needle),
                "query={query:?}"
            );
        }
    }

    #[test]
    fn large_history_entries_do_not_duplicate_the_payload() {
        let entry = clip("Ж".repeat(512 * 1024));
        assert!(matches!(&entry.search, SearchText::Indexed(_)));
        assert!(entry.search.heap_bytes() < 128 * 1024);
        assert_eq!(matcher("ж")(&entry), Some(0));
        assert_eq!(matcher("нет совпадения")(&entry), None);
    }
}
