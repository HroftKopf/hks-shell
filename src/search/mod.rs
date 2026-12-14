//! Search engine: a set of providers that turn a query string into ranked
//! results. Kept provider-generic so later sources (commands, files,
//! calculator, …) plug in without touching the launcher UI.

mod calc;
mod desktop;
mod files;
mod query;
mod ranking;
mod recent;
#[cfg(not(feature = "launcher-only"))]
mod settings;
mod usage;

pub use desktop::DesktopAppProvider;
pub use files::FileProvider;
pub(crate) use files::complete_dir;
pub use query::{Scope, SearchRequest};
pub use recent::record;

use crate::clipboard;
use std::collections::HashSet;
use std::path::PathBuf;

/// The active search scope. The user switches it explicitly (Tab), Spotlight
/// style, instead of typing flags. New scopes slot in as new variants.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Default: search every source at once (apps, files, clipboard, calc).
    All,
    /// Fuzzy-match installed applications by name.
    Apps,
    /// Match files under `$HOME` by name (a leading `.ext` filters by extension).
    Files,
    /// Clipboard history (filtered by the query); Enter re-copies.
    Clipboard,
}

/// Mode order (must match the selector-segment order and `index`).
pub const MODES: [Mode; 4] = [Mode::All, Mode::Apps, Mode::Files, Mode::Clipboard];

impl Mode {
    /// Cycle to the next scope (wraps around): All → Apps → Files → Clipboard.
    pub fn next(self) -> Mode {
        MODES[(self.index() + 1) % MODES.len()]
    }

    /// Cycle to the previous scope (wraps around).
    pub fn prev(self) -> Mode {
        MODES[(self.index() + MODES.len() - 1) % MODES.len()]
    }

    /// Fixed chip width per mode (logical px, spec).
    pub fn chip_width(self) -> f32 {
        match self {
            Mode::All => 52.0,
            Mode::Apps => 62.0,
            Mode::Files => 58.0,
            Mode::Clipboard => 92.0,
        }
    }

    /// Index of the mode (drives the highlighted selector segment).
    pub fn index(self) -> usize {
        match self {
            Mode::All => 0,
            Mode::Apps => 1,
            Mode::Files => 2,
            Mode::Clipboard => 3,
        }
    }

    /// Short label shown in the mode chip.
    pub fn label(self) -> &'static str {
        match self {
            Mode::All => "All",
            Mode::Apps => "Apps",
            Mode::Files => "Files",
            Mode::Clipboard => "Clipboard",
        }
    }

    /// Placeholder text shown when the query is empty (the mode chip shows the
    /// scope, so the input just says "Search").
    pub fn placeholder(self) -> &'static str {
        "Search"
    }
}

/// Which provider/source produced a result. Drives the kind label on the right
/// and (later) how ranking and the usage store treat the row. Renderer/behaviour
/// keys off this, never off the `icon`/`title` strings.
// Several variants (FileContent, DirectorySuggestion) are reserved for
// providers not yet wired up; they're already routed through ranking/rendering.
#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ResultSource {
    App,
    FileName,
    FileContent,
    Clipboard,
    Calculator,
    DirectorySuggestion,
    /// Built-in hks-shell settings, launched from the current executable.
    #[cfg(not(feature = "launcher-only"))]
    Settings,
    /// A non-selectable divider between the "recent" and "all" browse sections.
    Separator,
    /// A non-activatable informational row ("No results", "Indexing…").
    Informational,
}

impl ResultSource {
    /// Whether activations of this source should feed the personal usage store
    /// (Stage 5). Clipboard/calculator/informational/command never persist.
    pub fn persists_usage(self) -> bool {
        matches!(
            self,
            ResultSource::App | ResultSource::FileName | ResultSource::FileContent
        )
    }
}

/// A single result row.
#[derive(Clone)]
pub struct SearchResult {
    /// Stable identity for usage ranking (Stage 5), e.g. `app:<desktop-id>` or
    /// `file:<abs-path>`. `None` for ephemeral rows (calculator, clipboard,
    /// informational) that are never persisted.
    pub id: Option<String>,
    /// Which provider/source produced this row.
    pub source: ResultSource,
    pub title: String,
    pub subtitle: Option<String>,
    /// Freedesktop icon name (or absolute path) for the row icon.
    pub icon: Option<String>,
    /// Higher = better match.
    pub score: i64,
    pub action: Action,
}

impl SearchResult {
    /// Built-in applications own their complete icon tile, including the
    /// background and any decoration. External applications keep the
    /// standard launcher backing. New built-ins use a stable "builtin:" ID.
    pub fn uses_own_icon_tile(&self) -> bool {
        self.id
            .as_deref()
            .is_some_and(|id| id.starts_with("builtin:"))
            && self.icon.is_some()
            && matches!(self.action, Action::Launch { .. })
    }

    /// A non-activatable informational row ("No results", "Indexing…").
    pub fn info(message: &str, icon: Option<&str>) -> Self {
        SearchResult {
            id: None,
            source: ResultSource::Informational,
            title: message.to_string(),
            subtitle: None,
            icon: icon.map(str::to_string),
            score: 0,
            action: Action::None,
        }
    }

    /// A non-selectable divider row between browse sections (recent | all).
    pub fn separator() -> Self {
        SearchResult {
            id: None,
            source: ResultSource::Separator,
            title: String::new(),
            subtitle: None,
            icon: None,
            score: 0,
            action: Action::None,
        }
    }

    /// Whether this row can be selected/activated (separators and info rows
    /// can't). Navigation and initial selection skip non-selectable rows.
    pub fn is_selectable(&self) -> bool {
        !matches!(self.action, Action::None)
    }
}

/// What happens when a result is activated (Enter).
#[derive(Clone)]
pub enum Action {
    /// Spawn a program detached from the shell.
    Launch { program: String, args: Vec<String> },
    /// Open a file with its default handler (`xdg-open`).
    Open { path: PathBuf },
    /// Copy text to the Wayland clipboard (`wl-copy`).
    Copy { text: clipboard::Clip },
    /// No-op: an informational row (e.g. "Indexing…") that can't be activated.
    None,
}

impl Action {
    pub fn run(&self) {
        match self {
            Action::Launch { program, args } => {
                // Detached: the launched app outlives the launcher process. Its
                // std streams are redirected to /dev/null (a GUI app has no use
                // for our terminal), and the child is handed to the reaper so it
                // never lingers as a zombie in the long-lived daemon.
                match std::process::Command::new(program)
                    .args(args)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn()
                {
                    Ok(child) => crate::reap::reap(child),
                    Err(err) => eprintln!("failed to launch {program}: {err}"),
                }
            }
            Action::Open { path } => {
                match std::process::Command::new("xdg-open")
                    .arg(path)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn()
                {
                    Ok(child) => crate::reap::reap(child),
                    Err(err) => eprintln!("failed to open {}: {err}", path.display()),
                }
            }
            Action::Copy { text } => crate::clipboard::set(text),
            Action::None => {}
        }
    }
}

/// Identifies a provider — for routing, result dedup, and the future settings
/// hook-in. New providers (e.g. `Settings`) slot in as new variants.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ProviderId {
    Apps,
    Files,
    #[cfg(not(feature = "launcher-only"))]
    Settings,
}

/// A source of results for a query.
pub trait SearchProvider {
    /// Stable identity of this provider.
    fn id(&self) -> ProviderId;

    /// Whether this provider serves `mode`. The All mode includes every provider
    /// that opts in; a scoped mode includes only its own provider.
    fn supports(&self, mode: Mode) -> bool;

    fn search(&self, request: &SearchRequest) -> Vec<SearchResult>;

    /// This provider's whole catalogue, unfiltered (backs `/all`; the caller
    /// decides which providers to include via `supports`). Default: nothing.
    fn all(&self) -> Vec<SearchResult> {
        Vec::new()
    }

    /// Icon names this provider may return, for pre-warming the icon cache at
    /// startup. Default: none (providers with dynamic/file icons opt out).
    fn icon_names(&self) -> Vec<String> {
        Vec::new()
    }
}

/// Aggregates providers and ranks their combined results.
pub struct Search {
    providers: Vec<Box<dyn SearchProvider>>,
    /// Personal usage stats (frecency + query affinity) folded into ranking.
    usage: usage::UsageStore,
}

impl Search {
    pub fn new() -> Self {
        let providers: Vec<Box<dyn SearchProvider>> = vec![
            #[cfg(not(feature = "launcher-only"))]
            Box::new(settings::SettingsProvider::new()),
            Box::new(DesktopAppProvider::load()),
            Box::new(FileProvider::new()),
        ];
        Self {
            providers,
            usage: usage::UsageStore::load(),
        }
    }

    /// All icon names across providers, for pre-warming the icon cache.
    pub fn icon_names(&self) -> Vec<String> {
        self.providers.iter().flat_map(|p| p.icon_names()).collect()
    }

    /// Everything available in `mode` (the `/all` command), name-sorted and
    /// capped so a huge scope (e.g. every file) stays cheap to render. Clipboard
    /// history is owned by `App`, so it's passed in for the All scope.
    pub fn all(&self, mode: Mode, clipboard: &[clipboard::Clip]) -> Vec<SearchResult> {
        let mut results: Vec<SearchResult> = self
            .providers
            .iter()
            .filter(|p| p.supports(mode))
            .flat_map(|p| p.all())
            .collect();
        if matches!(mode, Mode::All) {
            results.extend(clipboard::matches(clipboard, "", 20));
        }
        results.sort_by_cached_key(|a| a.title.to_lowercase());
        results.truncate(150);
        results
    }

    /// Query all providers that serve `mode` and return the best results. For
    /// the All scope the clipboard snapshot joins the fan-out so its matches
    /// participate in the combined ranking.
    pub fn query(&self, mode: Mode, raw: &str, clipboard: &[clipboard::Clip]) -> Vec<SearchResult> {
        let request = SearchRequest::build(mode, raw);
        if !request.wants_results() {
            return Vec::new();
        }
        // A directory scope (`in:<dir>`) is inherently a file search — restrict
        // the fan-out to the file provider and drop clipboard, so apps/clips
        // don't clutter a directory-scoped query.
        let scoped = !matches!(request.scope, Scope::None);
        // Fan out to every provider that serves this mode (one provider for a
        // scoped mode; all of them for All), then rank the combined list.
        let mut results: Vec<SearchResult> = self
            .providers
            .iter()
            .filter(|provider| provider.supports(mode))
            .filter(|provider| !scoped || provider.id() == ProviderId::Files)
            .flat_map(|provider| provider.search(&request))
            .collect();
        // In the All scope, clipboard matches join the same ranked list.
        if matches!(mode, Mode::All) && !scoped {
            results.extend(clipboard::matches(clipboard, &request.term, 5));
        }
        ranking::combine(results, &request, &self.usage)
    }

    /// Record that the user activated `id` after typing `query` (personal usage
    /// ranking). Clipboard/calculator rows have no id and aren't persisted. Only
    /// updates memory; call [`flush_usage`](Self::flush_usage) to persist.
    pub fn record_usage(&mut self, id: &str, query: &str) {
        self.usage.record(id, query);
    }

    /// Persist any pending usage changes (called from the idle event-loop tick).
    pub fn flush_usage(&mut self) {
        self.usage.flush();
    }

    /// Empty-query browse listing for `mode`: the mode's recent items, then a
    /// separator, then everything else in the mode (deduped against recent).
    /// Shown the moment the launcher opens — distinct from `/all`.
    pub fn browse(&self, mode: Mode, clipboard: &[clipboard::Clip]) -> Vec<SearchResult> {
        let (recent, rest) = self.browse_sections(mode, clipboard);
        let mut out = recent;
        if !out.is_empty() && !rest.is_empty() {
            out.push(SearchResult::separator());
        }
        out.extend(rest);
        if out.iter().all(|r| !r.is_selectable()) {
            return vec![SearchResult::info("Start typing to search", None)];
        }
        out
    }

    /// The two browse sections for `mode`: `(recent, rest)`. `rest` is the mode's
    /// full catalogue with the recent items removed, so nothing repeats.
    fn browse_sections(
        &self,
        mode: Mode,
        clipboard: &[clipboard::Clip],
    ) -> (Vec<SearchResult>, Vec<SearchResult>) {
        // Recent section (selectable rows only — drop any "No recent…" filler).
        let recent: Vec<SearchResult> = match mode {
            Mode::Apps => recent::recent_apps_capped(6),
            Mode::Files => recent::recent_files_capped(8),
            Mode::Clipboard => clipboard::matches(clipboard, "", 5),
            Mode::All => {
                // Keep the recent block compact so the separator and the "all"
                // section are visible without scrolling past a wall of recents.
                let mut r = recent::recent_apps_capped(3);
                r.extend(recent::recent_files_capped(2));
                r.extend(clipboard::matches(clipboard, "", 1));
                r
            }
        }
        .into_iter()
        .filter(|r| r.is_selectable())
        .collect();

        // A preview can be identical for distinct clips. Both sections use
        // the same history snapshot, so compare the shared entries directly.
        let have_ids: HashSet<&str> = recent.iter().filter_map(|r| r.id.as_deref()).collect();
        let have_clips: Vec<_> = recent
            .iter()
            .filter_map(|row| match &row.action {
                Action::Copy { text } if row.source == ResultSource::Clipboard => Some(text),
                _ => None,
            })
            .collect();

        let full = match mode {
            // No provider serves Clipboard; browse straight from the snapshot.
            Mode::Clipboard => clipboard::matches(clipboard, "", 200),
            _ => self.all(mode, clipboard),
        };
        let rest: Vec<SearchResult> = full
            .into_iter()
            .filter(|r| r.is_selectable())
            .filter(|r| match (&r.id, &r.action) {
                (Some(id), _) => !have_ids.contains(id.as_str()),
                (None, Action::Copy { text }) if r.source == ResultSource::Clipboard => !have_clips
                    .iter()
                    .any(|recent| std::sync::Arc::ptr_eq(recent, text)),
                _ => true,
            })
            .take(80)
            .collect();

        (recent, rest)
    }
}

/// Automatic-calculator answer row for `input` (no `/c`), or `None` when the
/// input isn't unambiguously a math expression. See [`calc::detect_math_expression`].
pub fn calc_auto(input: &str) -> Option<SearchResult> {
    calc::auto(input)
}

#[test]
fn clipboard_browse_keeps_distinct_entries_with_the_same_preview() {
    let search = Search {
        providers: Vec::new(),
        usage: usage::UsageStore::default(),
    };
    let clips: Vec<clipboard::Clip> = (0..7)
        .map(|i| format!("{} {i}", "same prefix ".repeat(9)).into())
        .collect();
    let (recent, rest) = search.browse_sections(Mode::Clipboard, &clips);
    assert_eq!((recent.len(), rest.len()), (5, 2));
    assert_eq!(recent[0].title, rest[1].title);
    for (row, original) in recent.iter().chain(&rest).zip(&clips) {
        let Action::Copy { text } = &row.action else {
            panic!("expected clipboard action");
        };
        assert!(std::sync::Arc::ptr_eq(text, original));
    }
}
