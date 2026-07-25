//! File provider: indexes files under `$HOME` on a background thread at
//! startup, then matches file-mode queries by name (fuzzy) and an optional
//! extension filter. The walk skips hidden dirs and known noise dirs and is
//! capped, so it stays fast and bounded.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use super::{Action, Mode, Query, SearchProvider, SearchResult};

/// Directory names never descended into (relative to any parent).
const SKIP_DIRS: &[&str] = &[
    "node_modules",
    "target",
    "__pycache__",
    "venv",
    ".venv",
];

/// Hard cap on indexed files — protects memory and walk time in the worst case.
const MAX_FILES: usize = 100_000;

/// Most results the provider returns before the aggregator merges/truncates.
/// Keeping this small avoids cloning thousands of paths on every keystroke.
const MAX_RESULTS: usize = 25;

struct FileEntry {
    /// Original file name (shown in the result row).
    name: String,
    /// Lowercase file name, for cheap case-insensitive matching.
    name_lower: String,
    /// Lowercase extension without the dot (`""` when the file has none).
    ext: String,
    path: PathBuf,
}

/// Shared, background-filled index.
#[derive(Default)]
struct Index {
    ready: bool,
    entries: Vec<FileEntry>,
}

pub struct FileProvider {
    index: Arc<Mutex<Index>>,
}

impl FileProvider {
    /// Spawn the background walk and return immediately; queries before it
    /// finishes get a single "Indexing…" placeholder row.
    pub fn new() -> Self {
        let index = Arc::new(Mutex::new(Index::default()));
        let build_into = Arc::clone(&index);
        std::thread::spawn(move || build_index(&build_into));
        Self { index }
    }
}

impl SearchProvider for FileProvider {
    fn all(&self, mode: Mode) -> Vec<SearchResult> {
        if mode != Mode::Files {
            return Vec::new();
        }
        let index = self.index.lock().unwrap();
        if !index.ready {
            return vec![SearchResult {
                title: "Indexing files…".to_string(),
                subtitle: Some("hang on a second".to_string()),
                icon: Some("filetype:document".to_string()),
                score: i64::MAX,
                action: Action::None,
            }];
        }
        // Name-sorted, capped: the whole $HOME index is far too much to render.
        let mut refs: Vec<&FileEntry> = index.entries.iter().collect();
        refs.sort_by(|a, b| a.name_lower.cmp(&b.name_lower));
        refs.truncate(80);
        refs.into_iter()
            .map(|entry| SearchResult {
                title: entry.name.clone(),
                subtitle: entry.path.parent().map(|dir| dir.display().to_string()),
                icon: Some(icon_for_ext(&entry.ext).to_string()),
                score: 0,
                action: Action::Open {
                    path: entry.path.clone(),
                },
            })
            .collect()
    }

    fn search(&self, query: &Query) -> Vec<SearchResult> {
        let Query::Files { extension, term } = query else {
            return Vec::new();
        };

        let index = self.index.lock().unwrap();
        if !index.ready {
            return vec![SearchResult {
                title: "Indexing files…".to_string(),
                subtitle: Some("hang on a second".to_string()),
                icon: Some("filetype:document".to_string()),
                score: i64::MAX,
                action: Action::None,
            }];
        }

        let needle = term.to_ascii_lowercase();

        // Score cheaply first, keeping only indices — then build SearchResults
        // (which clone paths/strings) for the top handful, not every match.
        let mut scored: Vec<(i64, usize)> = index
            .entries
            .iter()
            .enumerate()
            .filter_map(|(i, entry)| {
                if let Some(ext) = extension {
                    if &entry.ext != ext {
                        return None;
                    }
                }
                let score = if needle.is_empty() {
                    // Extension-only query: rank shorter names first.
                    -(entry.name_lower.len() as i64)
                } else {
                    subsequence_score(&entry.name_lower, &needle)?
                };
                Some((score, i))
            })
            .collect();

        // Sorting (score, idx) pairs is cheap; the cost we avoid is cloning a
        // SearchResult for every match, so only the top slice is materialized.
        scored.sort_unstable_by(|a, b| b.0.cmp(&a.0));
        scored.truncate(MAX_RESULTS);

        scored
            .into_iter()
            .map(|(score, i)| {
                let entry = &index.entries[i];
                SearchResult {
                    title: entry.name.clone(),
                    subtitle: entry.path.parent().map(|dir| dir.display().to_string()),
                    icon: Some(icon_for_ext(&entry.ext).to_string()),
                    score,
                    action: Action::Open {
                        path: entry.path.clone(),
                    },
                }
            })
            .collect()
    }
}

/// Cheap fuzzy score: every char of `needle` (already lowercase) must appear in
/// order in `haystack` (already lowercase). Consecutive and early matches score
/// higher; shorter haystacks break ties. `None` if not a subsequence.
fn subsequence_score(haystack: &str, needle: &str) -> Option<i64> {
    let mut chars = haystack.bytes().enumerate();
    let mut score: i64 = 0;
    let mut prev: Option<usize> = None;
    let mut first: Option<usize> = None;

    for nb in needle.bytes() {
        loop {
            let (i, hb) = chars.next()?;
            if hb == nb {
                first.get_or_insert(i);
                score += if prev == Some(i.wrapping_sub(1)) { 4 } else { 1 };
                prev = Some(i);
                break;
            }
        }
    }
    // Reward matches that start early and short names.
    Some(score * 100 - first.unwrap_or(0) as i64 * 2 - haystack.len() as i64)
}

/// Walk `$HOME` depth-first (explicit stack), collecting regular files. Skips
/// hidden entries, symlinks (not followed → no loops), and `SKIP_DIRS`.
fn build_index(index: &Arc<Mutex<Index>>) {
    let mut entries = Vec::new();

    if let Ok(home) = std::env::var("HOME") {
        let mut stack = vec![PathBuf::from(home)];
        'walk: while let Some(dir) = stack.pop() {
            let Ok(read_dir) = std::fs::read_dir(&dir) else {
                continue;
            };
            for dir_entry in read_dir.flatten() {
                let name = dir_entry.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') {
                    continue; // hidden files and dirs
                }
                // file_type() does not follow symlinks, so symlinked dirs are
                // treated as non-dirs and never recursed into.
                let Ok(file_type) = dir_entry.file_type() else {
                    continue;
                };
                let path = dir_entry.path();
                if file_type.is_dir() {
                    if !SKIP_DIRS.contains(&name.as_str()) {
                        stack.push(path);
                    }
                } else if file_type.is_file() {
                    let ext = path
                        .extension()
                        .map(|e| e.to_string_lossy().to_ascii_lowercase())
                        .unwrap_or_default();
                    let name_lower = name.to_ascii_lowercase();
                    entries.push(FileEntry {
                        name,
                        name_lower,
                        ext,
                        path,
                    });
                    if entries.len() >= MAX_FILES {
                        break 'walk;
                    }
                }
            }
        }
    }

    let mut guard = index.lock().unwrap();
    guard.entries = entries;
    guard.ready = true;
}

/// Map a lowercase extension to a bundled file-type icon key (see
/// `renderer::icons`). Unknown types fall back to the generic document.
pub(super) fn icon_for_ext(ext: &str) -> &'static str {
    match ext {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "tiff" | "ico" | "heic" => {
            "filetype:image"
        }
        "mp4" | "mkv" | "webm" | "mov" | "avi" | "flv" | "wmv" | "m4v" => "filetype:video",
        "mp3" | "flac" | "wav" | "ogg" | "m4a" | "opus" | "aac" => "filetype:audio",
        "zip" | "tar" | "gz" | "xz" | "bz2" | "7z" | "rar" | "zst" | "appimage" => {
            "filetype:archive"
        }
        "rs" | "py" | "js" | "ts" | "c" | "cpp" | "h" | "hpp" | "go" | "java" | "rb" | "sh"
        | "toml" | "yaml" | "yml" | "json" | "lock" | "frag" | "vert" | "wgsl" | "kdl" | "nix"
        | "lua" | "html" | "css" => "filetype:code",
        _ => "filetype:document",
    }
}
