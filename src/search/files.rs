//! File provider: indexes files under `$HOME` on a background thread at startup,
//! then matches file-mode queries by name (fuzzy) with an optional `.ext` filter
//! and an optional `in:<dir>` directory scope. The walk skips hidden dirs and
//! known noise dirs and is capped, so it stays fast and bounded.
//!
//! Directory scopes are resolved against the *real* filesystem, not the index:
//! an explicit `in:<dir>` honours any directory that exists — including hidden
//! ones (`~/.config`) the index deliberately skips — via a bounded on-demand
//! walk. Inline directory completion ([`complete_dir`]) is filesystem-backed too.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashSet, VecDeque};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use super::query;
use super::{
    Action, Mode, ProviderId, ResultSource, Scope, SearchProvider, SearchRequest, SearchResult,
};

/// Directory names never descended into (relative to any parent).
const SKIP_DIRS: &[&str] = &["node_modules", "target", "__pycache__", "venv", ".venv"];

/// Hard cap on indexed files — protects memory and walk time in the worst case.
const MAX_FILES: usize = 100_000;

/// Most results the provider returns before the aggregator merges/truncates.
/// Keeping this small avoids cloning thousands of paths on every keystroke.
const MAX_RESULTS: usize = 25;
const BROWSE_LIMIT: usize = 80;

/// Hard cap on files collected by an on-demand `in:<dir>` walk (protects against
/// scoping into something huge like a browser cache under `~/.config`).
const SCOPE_WALK_MAX: usize = 20_000;

/// Max directory depth the on-demand scope walk descends. Config/source files
/// are shallow; cache junk is deep — combined with the breadth-first order this
/// keeps the useful files inside the budget.
const SCOPE_WALK_DEPTH: usize = 8;

struct FileEntry {
    // A bit per byte modulo 64. Collisions cost a full match, never a missed result.
    mask: u64,
    name_lower: Box<str>,
    ext: Box<str>,
    // Only keep a second spelling when lowercasing or lossy UTF-8 changed it.
    original: Option<Box<OsStr>>,
    parent: Arc<Path>,
}

/// Keep one allocation per directory, shared by its files and the scope set.
/// A trailing separator lets the byte-prefix filter include direct children.
fn directory(path: &Path) -> Arc<Path> {
    Arc::from(path.join(""))
}

fn byte_mask(text: &str) -> u64 {
    text.bytes().fold(0, |mask, b| mask | (1u64 << (b & 63)))
}

impl FileEntry {
    fn from_name(parent: &Arc<Path>, name: OsString) -> Self {
        let name_lower = name.to_string_lossy().to_lowercase().into_boxed_str();
        let ext = Path::new(&name)
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase().into_boxed_str())
            .unwrap_or_default();
        let original = (name != OsStr::new(&*name_lower)).then(|| name.into_boxed_os_str());
        Self {
            mask: byte_mask(&name_lower),
            name_lower,
            ext,
            original,
            parent: Arc::clone(parent),
        }
    }

    #[cfg(test)]
    fn new(path: PathBuf) -> Self {
        Self::from_name(
            &directory(path.parent().unwrap()),
            path.file_name().unwrap().to_owned(),
        )
    }

    fn row(&self, score: i64) -> SearchResult {
        let name = self
            .original
            .as_deref()
            .unwrap_or_else(|| OsStr::new(&*self.name_lower));
        let path = self.parent.join(name);
        SearchResult {
            id: Some(format!("file:{}", path.display())),
            source: ResultSource::FileName,
            title: name.to_string_lossy().into_owned(),
            subtitle: Some(file_details(&path, &self.ext)),
            icon: Some(icon_for_ext(&self.ext).to_string()),
            score,
            action: Action::Open { path },
        }
    }
}

/// Retain the smallest keys. The heap root is the worst retained key.
fn keep_best<T: Ord>(heap: &mut BinaryHeap<T>, item: T, limit: usize) {
    if heap.len() < limit {
        heap.push(item);
    } else if let Some(mut worst) = heap.peek_mut()
        && item < *worst
    {
        *worst = item;
    }
}

/// Published once, after the background walk has prepared the browse order.
struct Index {
    entries: Box<[FileEntry]>,
    browse: Box<[usize]>,
    dir_set: HashSet<Arc<Path>>,
}

impl Index {
    fn new(entries: Vec<FileEntry>, dir_set: HashSet<Arc<Path>>) -> Self {
        // Preserve the stable name sort (including duplicate basenames) without
        // sorting the full index or changing the traversal order used by ranking.
        let mut first = BinaryHeap::with_capacity(BROWSE_LIMIT);
        for (i, entry) in entries.iter().enumerate() {
            keep_best(&mut first, (entry.name_lower.as_ref(), i), BROWSE_LIMIT);
        }
        let browse = first
            .into_sorted_vec()
            .into_iter()
            .map(|(_, i)| i)
            .collect();
        Self {
            entries: entries.into_boxed_slice(),
            browse,
            dir_set,
        }
    }

    fn entry_bytes(&self) -> (usize, usize) {
        let payload = self
            .entries
            .iter()
            .map(|e| e.name_lower.len() + e.ext.len() + e.original.as_deref().map_or(0, OsStr::len))
            .sum();
        let storage = std::mem::size_of_val(&*self.entries) + std::mem::size_of_val(&*self.browse);
        (payload, storage)
    }
}

/// Last on-demand `in:<dir>` scope walk, cached so re-typing a term filters the
/// collected files in memory instead of re-walking the directory each keystroke.
#[derive(Default)]
struct ScopeCache {
    dir: Option<PathBuf>,
    files: Vec<FileEntry>,
}

pub struct FileProvider {
    index: Arc<OnceLock<Index>>,
    /// Single-entry cache for the most recent hidden/out-of-index scope walk.
    scope_cache: Mutex<ScopeCache>,
}

impl FileProvider {
    /// Spawn the background walk and return immediately; queries before it
    /// finishes get a single "Indexing…" placeholder row.
    pub fn new() -> Self {
        let index = Arc::new(OnceLock::new());
        let build_into = Arc::clone(&index);
        std::thread::spawn(move || {
            build_into.get_or_init(build_index);
        });
        Self {
            index,
            scope_cache: Mutex::new(ScopeCache::default()),
        }
    }
}

/// The "still indexing" placeholder row (sorts first via `i64::MAX`).
fn indexing_row() -> SearchResult {
    SearchResult {
        id: None,
        source: ResultSource::Informational,
        title: "Indexing files…".to_string(),
        subtitle: Some("hang on a second".to_string()),
        icon: Some("filetype:document".to_string()),
        score: i64::MAX,
        action: Action::None,
    }
}

/// A single non-selectable row shown when an `in:<dir>` scope names a directory
/// that doesn't exist — so we never silently fall back to a full search.
fn dir_not_found_row() -> SearchResult {
    SearchResult::info("Directory not found", Some("filetype:mode-files"))
}

/// Human-readable metadata for ranked files only; never stat every indexed
/// candidate. Missing metadata is omitted rather than invented.
pub(super) fn file_details(path: &Path, ext: &str) -> String {
    let kind = match ext {
        "pdf" => "PDF document".into(),
        "doc" | "docx" => "Word document".into(),
        "odt" => "OpenDocument text".into(),
        "pages" => "Pages document".into(),
        "xls" | "xlsx" => "Excel spreadsheet".into(),
        "ppt" | "pptx" => "PowerPoint presentation".into(),
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" => format!("{} image", ext.to_uppercase()),
        "mp4" | "mkv" | "webm" | "mov" => format!("{} video", ext.to_uppercase()),
        "mp3" | "flac" | "wav" | "ogg" => format!("{} audio", ext.to_uppercase()),
        "txt" => "Text document".into(),
        "rs" => "Rust source".into(),
        "py" => "Python source".into(),
        "" => "File".into(),
        _ => format!("{} file", ext.to_uppercase()),
    };
    let mut parts = vec![kind];
    if let Ok(meta) = std::fs::metadata(path) {
        let size = meta.len();
        let size_label = if size < 1024 {
            format!("{size} B")
        } else if size < 1024 * 1024 {
            format!("{:.1} KiB", size as f64 / 1024.0)
        } else if size < 1024 * 1024 * 1024 {
            format!("{:.1} MiB", size as f64 / 1048576.0)
        } else {
            format!("{:.1} GiB", size as f64 / 1073741824.0)
        };
        parts.push(size_label);
        if let Ok(time) = meta.modified() {
            if let Ok(elapsed) = time.duration_since(std::time::UNIX_EPOCH) {
                let secs = elapsed.as_secs();
                let (y, m, d) = civil_date((secs / 86400) as i64);
                parts.push(format!(
                    "{d:02}.{m:02}.{y:04} {:02}:{:02} UTC",
                    (secs / 3600) % 24,
                    (secs / 60) % 60
                ));
            }
        }
    }
    if let Some(parent) = path.parent() {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let location = home
            .as_ref()
            .and_then(|h| parent.strip_prefix(h).ok())
            .map(|p| {
                if p.as_os_str().is_empty() {
                    "~".to_owned()
                } else {
                    format!("~/{}", p.display())
                }
            })
            .unwrap_or_else(|| parent.display().to_string());
        parts.push(location);
    }
    parts.join(" · ")
}
// Gregorian date from Unix days, avoiding a date-time dependency.
fn civil_date(days: i64) -> (i64, i64, i64) {
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    (y + if m <= 2 { 1 } else { 0 }, m, d)
}

#[cfg(test)]
mod detail_tests {
    use super::*;
    #[test]
    fn dates_and_missing_file() {
        assert_eq!(civil_date(0), (1970, 1, 1));
        assert_eq!(civil_date(19782), (2024, 2, 29));
        let s = file_details(Path::new("/nonexistent-hks-test/example.pdf"), "pdf");
        assert!(s.starts_with("PDF document · "));
        assert!(!s.contains("UTC"));
    }
}

impl SearchProvider for FileProvider {
    fn id(&self) -> ProviderId {
        ProviderId::Files
    }

    fn supports(&self, mode: Mode) -> bool {
        matches!(mode, Mode::Files | Mode::All)
    }

    fn all(&self) -> Vec<SearchResult> {
        let Some(index) = self.index.get() else {
            return vec![indexing_row()];
        };
        // Refresh size and mtime when browsing, never cache the result rows.
        index
            .browse
            .iter()
            .map(|&i| index.entries[i].row(0))
            .collect()
    }

    fn search(&self, request: &SearchRequest) -> Vec<SearchResult> {
        let needle = request.term.to_lowercase();
        let extension = request.extension.as_deref();

        match &request.scope {
            // Still typing `in:<partial>` → the inline ghost in the search bar
            // handles completion; no directory rows in the list.
            Scope::Suggest(_) => Vec::new(),
            Scope::In(dir) => {
                let Some(index) = self.index.get() else {
                    return vec![indexing_row()];
                };
                if let Some(indexed_dir) = index.dir_set.get(dir.as_path()) {
                    return score_entries(&index.entries, Some(indexed_dir), &needle, extension);
                }
                if !dir.is_dir() {
                    return vec![dir_not_found_row()];
                }
                // Hidden / outside $HOME: honour the explicit scope with a
                // bounded breadth-first walk, cached per scope so re-typing a
                // term filters the collected files instead of re-walking.
                let mut cache = self.scope_cache.lock().unwrap();
                if cache.dir.as_deref() != Some(dir.as_path()) {
                    cache.files = walk_scope_files(dir);
                    cache.dir = Some(dir.clone());
                }
                score_entries(&cache.files, None, &needle, extension)
            }
            Scope::None => {
                let Some(index) = self.index.get() else {
                    return vec![indexing_row()];
                };
                score_entries(&index.entries, None, &needle, extension)
            }
        }
    }
}

/// Score a slice of file entries (optionally restricted to files under `scope`),
/// returning the top matches. Backs both the in-memory index and the cached
/// scope walk. Cheap: a bounded min-heap keeps only the best `MAX_RESULTS`
/// (score, index) pairs as it streams the whole index — O(n log K) instead of
/// sorting every candidate — and only those become `SearchResult`s.
fn score_entries(
    entries: &[FileEntry],
    scope: Option<&Path>,
    needle: &str,
    extension: Option<&str>,
) -> Vec<SearchResult> {
    // `Reverse` makes this a min-heap, so its top is the current worst match;
    // preserve the original (score, traversal index) tie break at the cutoff.
    let mut heap: BinaryHeap<Reverse<(i64, usize)>> = BinaryHeap::with_capacity(MAX_RESULTS);
    let required = byte_mask(needle);
    // The scope is the stored directory from this walk. Append a separator
    // once to distinguish e.g. "src/" from "src-old/" in the inner loop.
    let directory = scope.map(|dir| dir.join(""));
    let prefix = directory.as_ref().map(|d| d.as_os_str().as_encoded_bytes());
    for (i, entry) in entries.iter().enumerate() {
        if entry.mask & required != required {
            continue;
        }
        if let Some(ext) = extension
            && entry.ext.as_ref() != ext
        {
            continue;
        }
        if let Some(prefix) = prefix
            && !entry
                .parent
                .as_os_str()
                .as_encoded_bytes()
                .starts_with(prefix)
        {
            continue;
        }
        let score = if needle.is_empty() {
            -(entry.name_lower.len() as i64)
        } else {
            match subsequence_score(&entry.name_lower, needle) {
                Some(s) => s,
                None => continue,
            }
        };
        keep_best(&mut heap, Reverse((score, i)), MAX_RESULTS);
    }

    let mut scored: Vec<(i64, usize)> = heap.into_iter().map(|Reverse(pair)| pair).collect();
    // Highest score first; ties broken by original index for a stable, deterministic order.
    scored.sort_unstable_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored
        .into_iter()
        .map(|(score, i)| entries[i].row(score))
        .collect()
}

/// Collect the files under an explicit `in:<dir>` scope not covered by the index
/// (hidden or outside `$HOME`), **breadth-first** so shallow files (configs,
/// sources) are gathered before deep cache trees. Bounded by [`SCOPE_WALK_MAX`]
/// files and [`SCOPE_WALK_DEPTH`] levels. Skips the noise dirs but — since the
/// user explicitly asked for this directory — does not skip hidden entries.
/// Symlinks are not followed. The result is cached and scored by [`score_entries`].
fn walk_scope_files(root: &Path) -> Vec<FileEntry> {
    let mut files: Vec<FileEntry> = Vec::new();
    let mut queue: VecDeque<(PathBuf, usize)> = VecDeque::new();
    queue.push_back((root.to_path_buf(), 0));

    while let Some((dir, depth)) = queue.pop_front() {
        let Ok(read_dir) = std::fs::read_dir(&dir) else {
            continue;
        };
        let parent = directory(&dir);
        for dir_entry in read_dir.flatten() {
            let Ok(file_type) = dir_entry.file_type() else {
                continue;
            };
            if file_type.is_dir() {
                if depth < SCOPE_WALK_DEPTH
                    && !SKIP_DIRS.contains(&dir_entry.file_name().to_string_lossy().as_ref())
                {
                    queue.push_back((dir_entry.path(), depth + 1));
                }
            } else if file_type.is_file() {
                files.push(FileEntry::from_name(&parent, dir_entry.file_name()));
                if files.len() >= SCOPE_WALK_MAX {
                    return files;
                }
            }
        }
    }
    files
}

/// Inline directory completion for a partial `in:<partial>` path, filesystem-
/// backed (so hidden directories complete too). Returns the completed partial
/// string (same style the user typed — `~/…` or relative), or `None` when
/// nothing matches. The caller derives the ghost tail as the suffix beyond
/// `partial`. Reads only the immediate parent directory (one cheap `read_dir`).
pub(crate) fn complete_dir(partial: &str) -> Option<String> {
    // Split the partial into the parent part (kept verbatim for redisplay) and
    // the last component being typed as a prefix.
    let (parent_part, prefix) = match partial.rfind('/') {
        Some(i) => (&partial[..=i], &partial[i + 1..]),
        None => ("", partial),
    };
    let parent_dir = query::resolve_scope(if parent_part.is_empty() {
        ""
    } else {
        parent_part
    });

    // Collect matching sub-directory names (prefer a case-sensitive prefix, then
    // fall back to case-insensitive), then pick the shortest/alphabetically
    // first so the ghost is stable.
    let prefix_lower = prefix.to_lowercase();
    let mut exact: Vec<String> = Vec::new();
    let mut ci: Vec<String> = Vec::new();
    for dir_entry in std::fs::read_dir(&parent_dir).ok()?.flatten() {
        let Ok(file_type) = dir_entry.file_type() else {
            continue;
        };
        if !file_type.is_dir() {
            continue;
        }
        let name = dir_entry.file_name().to_string_lossy().into_owned();
        if name.starts_with(prefix) {
            exact.push(name);
        } else if name.to_lowercase().starts_with(&prefix_lower) {
            ci.push(name);
        }
    }
    let pool = if !exact.is_empty() {
        &mut exact
    } else {
        &mut ci
    };
    pool.sort_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));
    let name = pool.first()?;
    Some(format!("{parent_part}{name}"))
}

/// Cheap fuzzy score: every char of `needle` (already lowercase) must appear in
/// order in `haystack` (already lowercase). Consecutive and early matches score
/// higher; shorter haystacks break ties. `None` if not a subsequence.
///
/// Iterates by `char`, not byte, so multi-byte (non-ASCII) letters match as
/// whole units — a byte scan can straddle two different characters and both
/// mis-match and mis-score. Positions and the length penalty are in chars too.
fn subsequence_score(haystack: &str, needle: &str) -> Option<i64> {
    let mut chars = haystack.chars().enumerate();
    let mut score: i64 = 0;
    let mut prev: Option<usize> = None;
    let mut first: Option<usize> = None;

    for nc in needle.chars() {
        loop {
            let (i, hc) = chars.next()?;
            if hc == nc {
                first.get_or_insert(i);
                score += if prev == Some(i.wrapping_sub(1)) {
                    4
                } else {
                    1
                };
                prev = Some(i);
                break;
            }
        }
    }
    // Reward matches that start early and short names.
    Some(score * 100 - first.unwrap_or(0) as i64 * 2 - haystack.chars().count() as i64)
}

/// Walk `$HOME` breadth-first (explicit queue), collecting regular files and
/// recording the (non-hidden) directories walked. Skips hidden entries,
/// symlinks (not followed → no loops), and `SKIP_DIRS`. Breadth-first so that
/// when the [`MAX_FILES`] cap truncates the walk, the shallow files people
/// actually search (documents, sources) are already in — not whatever deep
/// subtree a depth-first walk happened to descend into first.
fn build_index() -> Index {
    let mut entries = Vec::new();
    let mut dir_set = HashSet::new();

    if let Ok(home) = std::env::var("HOME") {
        let home = directory(Path::new(&home));
        let mut queue = VecDeque::from([Arc::clone(&home)]);
        dir_set.insert(home);
        'walk: while let Some(dir) = queue.pop_front() {
            let Ok(read_dir) = std::fs::read_dir(&dir) else {
                continue;
            };
            for dir_entry in read_dir.flatten() {
                let os_name = dir_entry.file_name();
                if os_name.as_encoded_bytes().starts_with(b".") {
                    continue; // hidden files and dirs
                }
                // file_type() does not follow symlinks, so symlinked dirs are
                // treated as non-dirs and never recursed into.
                let Ok(file_type) = dir_entry.file_type() else {
                    continue;
                };
                if file_type.is_dir() {
                    if !SKIP_DIRS.contains(&os_name.to_string_lossy().as_ref()) {
                        let child = directory(&dir_entry.path());
                        dir_set.insert(Arc::clone(&child));
                        queue.push_back(child);
                    }
                } else if file_type.is_file() {
                    entries.push(FileEntry::from_name(&dir, os_name));
                    if entries.len() >= MAX_FILES {
                        break 'walk;
                    }
                }
            }
        }
    }

    let index = Index::new(entries, dir_set);
    if std::env::var_os("HKS_MEMORY_PROFILE").is_some() {
        let (entry_payload, entry_storage) = index.entry_bytes();
        let directory_payload: usize = index.dir_set.iter().map(|p| p.as_os_str().len()).sum();
        // Approximate hash table entries and the two reference counters per Arc.
        let directory_storage = index.dir_set.capacity() * std::mem::size_of::<Arc<Path>>()
            + index.dir_set.len() * 2 * std::mem::size_of::<usize>();
        eprintln!(
            "[memory] file-index files={} dirs={} entry_payload_bytes={} entry_storage_bytes={} dir_payload_bytes={} dir_storage_est_bytes={}",
            index.entries.len(),
            index.dir_set.len(),
            entry_payload,
            entry_storage,
            directory_payload,
            directory_storage
        );
    }
    index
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subsequence_matches_in_order() {
        // Plain ASCII subsequence still behaves.
        assert!(subsequence_score("firefox", "ffx").is_some());
        assert!(subsequence_score("firefox", "xf").is_none());
        // Adjacent matches outscore scattered ones.
        let tight = subsequence_score("readme", "rea").unwrap();
        let loose = subsequence_score("re a d m e", "rae");
        assert!(loose.is_none() || tight > loose.unwrap());
    }

    #[test]
    fn subsequence_is_unicode_case_insensitive() {
        // How `search()` prepares the query and how the index stores the name.
        let needle = "über".to_lowercase();
        let name_lower = "Über Café.txt".to_lowercase();
        assert!(
            subsequence_score(&name_lower, &needle).is_some(),
            "lowercased query must match the lowercased non-ASCII name"
        );

        // The old ASCII-only path left `Ü` uppercase, so a `ü` query missed it.
        let name_ascii = "Über Café.txt".to_ascii_lowercase();
        assert!(
            subsequence_score(&name_ascii, &needle).is_none(),
            "regression guard for the previous to_ascii_lowercase() behaviour"
        );
    }

    #[test]
    fn subsequence_iterates_whole_chars() {
        // Multi-byte letters match as units and never split across chars — a
        // needle char equal to a haystack char scores; a different accented
        // letter that merely shares a leading UTF-8 byte does not.
        assert!(subsequence_score("café", "é").is_some());
        assert!(subsequence_score("café", "ñ").is_none());
    }

    fn mk_entry(name: &str) -> FileEntry {
        FileEntry::new(PathBuf::from("/tmp").join(name))
    }

    #[test]
    fn siblings_share_one_directory_and_preserve_distinct_spellings() {
        let dir = directory(Path::new("/work/src"));
        let dirs = HashSet::from([Arc::clone(&dir)]);
        let lower = FileEntry::from_name(&dir, "март.txt".into());
        let mixed = FileEntry::from_name(&dir, "Март.TXT".into());
        assert!(Arc::ptr_eq(&lower.parent, &mixed.parent));
        assert!(Arc::ptr_eq(
            &mixed.parent,
            dirs.get(Path::new("/work/src")).unwrap()
        ));
        assert!(lower.original.is_none());
        assert_eq!(lower.name_lower, mixed.name_lower);
        assert_eq!(lower.row(0).id.as_deref(), Some("file:/work/src/март.txt"));
        assert_eq!(mixed.row(0).id.as_deref(), Some("file:/work/src/Март.TXT"));
    }

    #[test]
    fn result_keeps_raw_path_even_for_lossy_display_names() {
        use std::os::unix::ffi::OsStrExt;
        let path = PathBuf::from(std::ffi::OsStr::from_bytes(b"/tmp/Foo\xff.TXT"));
        let entry = FileEntry::new(path.clone());
        let row = entry.row(1);
        assert_eq!(row.title, "Foo�.TXT");
        assert_eq!(entry.ext.as_ref(), "txt");
        assert!(matches!(row.action, Action::Open { path: p } if p == path));
    }

    #[test]
    fn cached_browse_matches_stable_sort_across_the_cutoff() {
        let entries = (0..210)
            .map(|i| mk_entry(["Report", "report", "z", "café", "A"][i % 5]))
            .collect();
        let index = Index::new(entries, HashSet::new());
        let mut order: Vec<_> = (0..index.entries.len()).collect();
        order.sort_by_key(|&i| &index.entries[i].name_lower);
        assert_eq!(&*index.browse, &order[..BROWSE_LIMIT]);
        assert!(Index::new(vec![], HashSet::new()).browse.is_empty());
    }

    #[test]
    fn indexed_scope_matches_only_descendants_and_keeps_original_spelling() {
        let files = [
            "src/Март.TXT",
            "src/nested/март.txt",
            "src-old/март.txt",
            "src/Март.png",
        ]
        .map(mk_entry);
        for scope in ["/", "/tmp", "/tmp/src", "/tmp/src/", "/tmp/src/nested"] {
            let actual = score_entries(&files, Some(Path::new(scope)), "мрт", Some("txt"));
            let expected: Vec<_> = files
                .iter()
                .filter(|f| f.parent.starts_with(scope) && &*f.ext == "txt")
                .map(|f| f.row(0).id)
                .collect();
            assert_eq!(
                actual.iter().map(|r| r.id.clone()).collect::<Vec<_>>(),
                expected
            );
            assert_eq!(actual.last().unwrap().title, "март.txt");
        }
        let first = score_entries(&files, Some(Path::new("/tmp/src")), "мрт", Some("txt"));
        assert_eq!(first[0].title, "Март.TXT");
    }

    #[test]
    fn prefilter_and_heap_match_an_exhaustive_search() {
        let files: Vec<_> = (0..180)
            .map(|i| {
                let base = [
                    "A", "A@", "café", "дом", "дома", "file", "Дом", "東京", "ABC",
                ][i % 9];
                mk_entry(&format!("{i}/{base}.RS"))
            })
            .collect();
        for query in ["a", "дм", "東", "é", "r", "ss", "fa", "xyz", ""] {
            let mut reference: Vec<_> = files
                .iter()
                .enumerate()
                .filter_map(|(i, f)| {
                    let score = if query.is_empty() {
                        -(f.name_lower.len() as i64)
                    } else {
                        subsequence_score(&f.name_lower, query)?
                    };
                    Some((score, i))
                })
                .collect();
            reference.sort_unstable_by(|a, b| b.cmp(a));
            reference.truncate(MAX_RESULTS);
            reference.sort_unstable_by_key(|&(score, i)| (Reverse(score), i));
            let expected: Vec<_> = reference
                .iter()
                .map(|&(s, i)| (s, files[i].row(s).id))
                .collect();
            let actual: Vec<_> = score_entries(&files, None, query, None)
                .into_iter()
                .map(|r| (r.score, r.id))
                .collect();
            assert_eq!(actual, expected, "{query}");
        }
    }

    #[test]
    fn score_entries_keeps_top_k_sorted() {
        // More matches than the cap, and a non-matching entry that must be dropped.
        let mut entries = vec![mk_entry("zzz")];
        for n in 0..(MAX_RESULTS + 10) {
            // Longer names carry a bigger length penalty → strictly lower score,
            // giving a deterministic ranking to check the top-K selection against.
            entries.push(mk_entry(&format!("app{}", "x".repeat(n))));
        }

        let out = score_entries(&entries, None, "app", None);

        assert_eq!(out.len(), MAX_RESULTS, "capped to the best MAX_RESULTS");
        assert_eq!(out[0].title, "app", "shortest match scores highest");
        assert!(
            out.iter().all(|r| r.title != "zzz"),
            "non-matching entry is excluded"
        );
        let scores: Vec<i64> = out.iter().map(|r| r.score).collect();
        assert!(
            scores.windows(2).all(|w| w[0] >= w[1]),
            "results are ordered by descending score"
        );
    }
}

#[cfg(test)]
mod bench;
