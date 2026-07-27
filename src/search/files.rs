//! File provider: indexes files (and their directories) under `$HOME` on a
//! background thread at startup, then matches file-mode queries by name (fuzzy)
//! with an optional `.ext` filter and an optional `in:<dir>` directory scope.
//! The walk skips hidden dirs and known noise dirs and is capped, so it stays
//! fast and bounded.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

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

/// Most directory completions offered for an `in:<partial>` query.
const MAX_DIR_SUGGESTIONS: usize = 8;

struct FileEntry {
    /// Original file name (shown in the result row).
    name: String,
    /// Lowercase file name, for cheap case-insensitive matching.
    name_lower: String,
    /// Lowercase extension without the dot (`""` when the file has none).
    ext: String,
    path: PathBuf,
}

/// An indexed directory — used to resolve/validate `in:` scopes and to offer
/// completions while the user types one. Existence checks go through
/// [`Index::dir_set`]; this only needs the home-relative path for matching.
struct DirEntry {
    /// Path relative to `$HOME` for display + matching (e.g. `Projects/hks-shell`).
    rel: String,
    rel_lower: String,
}

/// Shared, background-filled index.
#[derive(Default)]
struct Index {
    ready: bool,
    entries: Vec<FileEntry>,
    dirs: Vec<DirEntry>,
    /// Exact directory paths, for O(1) `in:` existence checks without touching
    /// the filesystem on every keystroke.
    dir_set: HashSet<PathBuf>,
}

impl Index {
    /// Whether `dir` is a known (indexed) directory.
    fn has_dir(&self, dir: &Path) -> bool {
        self.dir_set.contains(dir)
    }

    /// Directory completions for a partial `in:<partial>` path, best first.
    fn suggest_dirs(&self, partial: &str) -> Vec<SearchResult> {
        // Match against the home-relative path; tolerate a typed `~/` / `~`.
        let needle = partial
            .strip_prefix("~/")
            .or_else(|| partial.strip_prefix('~'))
            .unwrap_or(partial)
            .to_ascii_lowercase();

        let mut scored: Vec<(i64, &DirEntry)> = self
            .dirs
            .iter()
            .filter_map(|d| {
                if needle.is_empty() {
                    // Offer shallow top-level directories first.
                    return Some((-(d.rel.matches('/').count() as i64) * 100, d));
                }
                let pos = d.rel_lower.find(&needle)?;
                let last = d.rel_lower.rsplit('/').next().unwrap_or(&d.rel_lower);
                // Prefer a match in the last component, matches that start early,
                // and shallower directories; break ties alphabetically (via idx).
                let mut score = 1000 - pos as i64 - d.rel.matches('/').count() as i64 * 30;
                if last.starts_with(&needle) {
                    score += 500;
                }
                Some((score, d))
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.rel_lower.cmp(&b.1.rel_lower)));
        scored.truncate(MAX_DIR_SUGGESTIONS);

        scored.into_iter().map(|(_, d)| dir_suggestion(d)).collect()
    }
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
/// that isn't in the index — so we never silently fall back to a full search.
fn dir_not_found_row() -> SearchResult {
    SearchResult::info("Directory not found", Some("filetype:mode-files"))
}

/// A directory-completion row: activating it fills the query with the finished
/// `in:<dir>` scope (quoted when it contains spaces) plus a trailing space.
fn dir_suggestion(dir: &DirEntry) -> SearchResult {
    let display = format!("~/{}", dir.rel);
    let fill = if dir.rel.contains(' ') {
        format!("in:\"{display}\" ")
    } else {
        format!("in:{display} ")
    };
    SearchResult {
        id: None,
        source: ResultSource::DirectorySuggestion,
        title: display,
        subtitle: None,
        icon: Some("filetype:mode-files".to_string()),
        score: 0,
        action: Action::Fill { text: fill },
    }
}

/// Build a file result row for `entry` with the given match score.
fn file_row(entry: &FileEntry, score: i64) -> SearchResult {
    SearchResult {
        id: Some(format!("file:{}", entry.path.display())),
        source: ResultSource::FileName,
        title: entry.name.clone(),
        subtitle: entry.path.parent().map(|dir| dir.display().to_string()),
        icon: Some(icon_for_ext(&entry.ext).to_string()),
        score,
        action: Action::Open {
            path: entry.path.clone(),
        },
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
        let index = self.index.lock().unwrap();
        if !index.ready {
            return vec![indexing_row()];
        }
        // Name-sorted, capped: the whole $HOME index is far too much to render.
        let mut refs: Vec<&FileEntry> = index.entries.iter().collect();
        refs.sort_by(|a, b| a.name_lower.cmp(&b.name_lower));
        refs.truncate(80);
        refs.into_iter().map(|entry| file_row(entry, 0)).collect()
    }

    fn search(&self, request: &SearchRequest) -> Vec<SearchResult> {
        let index = self.index.lock().unwrap();
        if !index.ready {
            return vec![indexing_row()];
        }

        // Directory-scope handling.
        let scope_dir: Option<&Path> = match &request.scope {
            // Still typing `in:<partial>` → offer directory completions instead
            // of file matches.
            Scope::Suggest(partial) => return index.suggest_dirs(partial),
            // A committed scope must name a known directory, else a single info
            // row — never a full $HOME search.
            Scope::In(dir) => {
                if !index.has_dir(dir) {
                    return vec![dir_not_found_row()];
                }
                Some(dir.as_path())
            }
            Scope::None => None,
        };

        let extension = request.extension.as_ref();
        let needle = request.term.to_ascii_lowercase();

        // Score cheaply first, keeping only indices — then build SearchResults
        // (which clone paths/strings) for the top handful, not every match.
        let mut scored: Vec<(i64, usize)> = index
            .entries
            .iter()
            .enumerate()
            .filter_map(|(i, entry)| {
                // `starts_with` is component-wise and purely in-memory (no fs).
                if let Some(dir) = scope_dir {
                    if !entry.path.starts_with(dir) {
                        return None;
                    }
                }
                if let Some(ext) = extension {
                    if &entry.ext != ext {
                        return None;
                    }
                }
                let score = if needle.is_empty() {
                    // Extension-only / bare-scope query: rank shorter names first.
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
            .map(|(score, i)| file_row(&index.entries[i], score))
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
    Some(score * 100 - first.unwrap_or(0) as i64 * 2 - haystack.len() as i64)
}

/// Walk `$HOME` depth-first (explicit stack), collecting regular files and the
/// directories they live in. Skips hidden entries, symlinks (not followed → no
/// loops), and `SKIP_DIRS`.
fn build_index(index: &Arc<Mutex<Index>>) {
    let mut entries = Vec::new();
    let mut dirs = Vec::new();
    let mut dir_set = HashSet::new();

    if let Ok(home) = std::env::var("HOME") {
        let home = PathBuf::from(home);
        let mut stack = vec![home.clone()];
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
                        // Record the directory (for `in:` scope + completions),
                        // then descend into it.
                        if let Ok(rel) = path.strip_prefix(&home) {
                            let rel = rel.to_string_lossy().into_owned();
                            let rel_lower = rel.to_ascii_lowercase();
                            dirs.push(DirEntry { rel, rel_lower });
                            dir_set.insert(path.clone());
                        }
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
        // The home directory itself is a valid `in:~` scope.
        dir_set.insert(home);
    }

    let mut guard = index.lock().unwrap();
    guard.entries = entries;
    guard.dirs = dirs;
    guard.dir_set = dir_set;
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
