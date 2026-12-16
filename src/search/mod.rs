//! Search engine: a set of providers that turn a query string into ranked
//! results. Kept provider-generic so later sources (commands, files,
//! calculator, …) plug in without touching the launcher UI.

mod background;
mod calc;
mod clipboard_worker;
mod desktop;
mod files;
mod query;
mod ranking;
mod recent;
#[cfg(full_shell)]
mod settings;
mod usage;

pub use files::FileProvider;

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

    /// Index of the mode (drives the highlighted selector segment).
    pub fn index(self) -> usize {
        match self {
            Mode::All => 0,
            Mode::Apps => 1,
            Mode::Files => 2,
            Mode::Clipboard => 3,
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
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ResultSource {
    App,
    FileName,
    Clipboard,
    Calculator,
    /// Built-in hks-shell settings, launched from the current executable.
    #[cfg(full_shell)]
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
        matches!(self, ResultSource::App | ResultSource::FileName)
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
    Launch {
        program: String,
        args: Vec<String>,
        terminal: bool,
        working_dir: Option<PathBuf>,
    },
    /// Open a file with its default handler (`xdg-open`).
    Open { path: PathBuf },
    /// Copy text to the Wayland clipboard (`wl-copy`).
    Copy { text: clipboard::Clip },
    /// No-op: an informational row (e.g. "Indexing…") that can't be activated.
    None,
}

impl Action {
    pub fn run(&self) -> Result<Option<crate::launch::Pending>, &'static str> {
        match self {
            Action::Launch {
                program,
                args,
                terminal,
                working_dir,
            } => crate::launch::application(program, args, *terminal, working_dir.as_deref())
                .map(Some),
            Action::Open { path } => crate::launch::open(path).map(Some),
            Action::Copy { text } => {
                crate::clipboard::set(text);
                Ok(None)
            }
            Action::None => Ok(None),
        }
    }
}

/// Identifies a provider — for routing, result dedup, and the future settings
/// hook-in. New providers (e.g. `Settings`) slot in as new variants.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ProviderId {
    Apps,
    Files,
    #[cfg(full_shell)]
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
#[derive(Default)]
pub struct Search {
    apps: Option<desktop::watch::Updates>,
    worker: Option<background::Worker>,
    clipboard_worker: Option<clipboard_worker::Worker>,
    clipboard_pending: bool,
    clipboard_rows: Vec<SearchResult>,
    pending: bool,
    provisional_mode: Option<Mode>,
    snapshot: background::Snapshot,
    providers: Vec<Box<dyn SearchProvider>>,
    /// Personal usage stats (frecency + query affinity) folded into ranking.
    usage: usage::UsageStore,
}

impl Search {
    pub fn new() -> Self {
        let (desktop, apps) = desktop::watch::Updates::start();
        let providers: Vec<Box<dyn SearchProvider>> = vec![
            #[cfg(full_shell)]
            Box::new(settings::SettingsProvider),
            Box::new(desktop),
        ];
        let worker = background::Worker::spawn();
        let clipboard_worker = clipboard_worker::Worker::spawn(worker.shared_ready());
        Self {
            providers,
            apps,
            worker: Some(worker),
            clipboard_worker: Some(clipboard_worker),
            usage: usage::UsageStore::load(),
            ..Self::default()
        }
    }

    pub fn begin(&mut self, mode: Mode, raw: &str, history: &[clipboard::Clip]) {
        let request = SearchRequest::build(mode, raw);
        let plain = matches!(mode, Mode::All | Mode::Files)
            && request.wants_results()
            && matches!(request.scope, Scope::None)
            && !raw.trim_start().starts_with('/');
        let mut next = background::Snapshot::default();
        if plain && self.provisional_mode == Some(mode) {
            next.rows = std::mem::take(&mut self.snapshot.rows);
            files::retain_matching_rows(&mut next.rows, &request);
        }
        self.provisional_mode = plain.then_some(mode);
        self.snapshot = next;
        self.clipboard_rows.clear();
        let clipboard_query = !raw.trim().is_empty()
            && (mode == Mode::Clipboard
                || (mode == Mode::All && matches!(request.scope, Scope::None)));
        self.clipboard_pending = self.clipboard_worker.as_ref().is_some_and(|worker| {
            if clipboard_query {
                let term = if mode == Mode::Clipboard {
                    raw
                } else {
                    &request.term
                };
                worker.submit(mode, term, history)
            } else {
                worker.cancel();
                false
            }
        });
        self.pending = self
            .worker
            .as_ref()
            .is_some_and(|worker| worker.submit(mode, raw));
    }

    pub fn cancel(&mut self) {
        if let Some(worker) = &self.worker {
            worker.cancel();
        }
        if let Some(worker) = &self.clipboard_worker {
            worker.cancel();
        }
        self.clipboard_pending = false;
        self.clipboard_rows.clear();
        self.pending = false;
        self.provisional_mode = None;
        self.snapshot = background::Snapshot::default();
    }

    /// Take ready data without waiting for any filesystem operation.
    pub fn poll(&mut self, mode: Mode) -> bool {
        let mut changed = false;
        if let Some(next) = self.apps.as_ref().and_then(|apps| apps.take())
            && let Some(provider) = self
                .providers
                .iter_mut()
                .find(|p| p.id() == ProviderId::Apps)
        {
            *provider = Box::new(next);
            changed = matches!(mode, Mode::All | Mode::Apps);
        }
        if let Some(result) = self.worker.as_ref().and_then(|w| w.take()) {
            self.pending = false;
            self.snapshot = result;
            changed = true;
        }
        if let Some(rows) = self
            .clipboard_worker
            .as_ref()
            .and_then(|worker| worker.take())
        {
            self.clipboard_pending = false;
            self.clipboard_rows = rows;
            changed = true;
        }
        changed
    }

    pub fn ready_fd(&self) -> Option<std::os::fd::BorrowedFd<'_>> {
        self.worker.as_ref().map(background::Worker::ready_fd)
    }

    pub fn drain_ready(&self) {
        if let Some(worker) = &self.worker {
            worker.drain_ready();
        }
    }

    pub fn pending(&self) -> bool {
        self.pending || self.clipboard_pending
    }

    pub fn clipboard_pending(&self) -> bool {
        self.clipboard_pending
    }

    pub fn clipboard_results(&self) -> Vec<SearchResult> {
        if self.clipboard_pending {
            vec![SearchResult::info(
                "Searching clipboard…",
                Some("filetype:clip"),
            )]
        } else {
            self.clipboard_rows.clone()
        }
    }

    pub fn wait_ready(&self, budget: std::time::Duration) {
        if self.pending
            && let Some(worker) = &self.worker
        {
            worker.wait_ready(budget);
        }
    }

    pub fn completion(&self, partial: &str) -> Option<&str> {
        self.snapshot
            .completion
            .as_ref()
            .filter(|(key, _)| key == partial)
            .map(|(_, full)| full.as_str())
    }

    /// All icon names across providers, for pre-warming the icon cache.
    pub fn icon_names(&self) -> Vec<String> {
        self.providers.iter().flat_map(|p| p.icon_names()).collect()
    }

    /// Resolve recent desktop IDs against the complete catalogue before
    /// limiting the number of visible rows.
    fn catalogue(&self, mode: Mode, clipboard: &[clipboard::Clip]) -> Vec<SearchResult> {
        let mut results: Vec<SearchResult> = self
            .providers
            .iter()
            .filter(|p| p.supports(mode))
            .flat_map(|p| p.all())
            .collect();
        if matches!(mode, Mode::All | Mode::Files) {
            results.extend_from_slice(&self.snapshot.rows);
        }
        if matches!(mode, Mode::All) {
            results.extend(clipboard::matches(clipboard, "", 20));
        }
        results.sort_by_cached_key(|a| a.title.to_lowercase());
        results
    }

    /// Query all providers that serve `mode` and return the best results. For
    /// the All scope the clipboard snapshot joins the fan-out so its matches
    /// participate in the combined ranking.
    pub fn query(&self, mode: Mode, raw: &str) -> Vec<SearchResult> {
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
            .filter(|provider| provider.supports(request.mode))
            .filter(|provider| !scoped || provider.id() == ProviderId::Files)
            .flat_map(|provider| provider.search(&request))
            .collect();
        results.extend_from_slice(&self.snapshot.rows);
        // In the All scope, clipboard matches join the same ranked list.
        if matches!(mode, Mode::All) && !scoped {
            results.extend_from_slice(&self.clipboard_rows);
        }
        if results.is_empty() {
            if self.pending {
                return vec![files::indexing_row()];
            }
            if self.clipboard_pending {
                return self.clipboard_results();
            }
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
            if self.pending {
                return vec![files::indexing_row()];
            }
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
        let full = match mode {
            // No provider serves Clipboard; browse straight from the snapshot.
            Mode::Clipboard => clipboard::matches(clipboard, "", 200),
            _ => self.catalogue(mode, clipboard),
        };
        // Recent section (selectable rows only — drop any "No recent…" filler).
        let recent: Vec<SearchResult> = match mode {
            Mode::Apps => recent::resolve_recent(&self.snapshot.recent_apps, &full, 6),
            Mode::Files => self.snapshot.recent_files.clone(),
            Mode::Clipboard => clipboard::matches(clipboard, "", 5),
            Mode::All => {
                // Keep the recent block compact so the separator and the "all"
                // section are visible without scrolling past a wall of recents.
                let mut r = recent::resolve_recent(&self.snapshot.recent_apps, &full, 3);
                r.extend_from_slice(&self.snapshot.recent_files);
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

        let rest: Vec<SearchResult> = full
            .into_iter()
            .take(150)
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
    let search = Search::default();
    let clips: Vec<clipboard::Clip> = (0..7)
        .map(|i| clipboard::clip(format!("{} {i}", "same prefix ".repeat(9))))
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

#[test]
fn clipboard_query_is_case_insensitive_in_all_and_clipboard_modes() {
    let mut search = Search::default();
    let clip = clipboard::clip("Привет мир".to_owned());
    let clips = [clip];
    for query in ["привет", "Привет", "ПРИВЕТ", "пРиВеТ"] {
        search.clipboard_rows = clipboard::matches(&clips, query, 5);
        let all = search.query(Mode::All, query);
        let dedicated = clipboard::results(&clips, query);
        for rows in [all, dedicated] {
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].title, "Привет мир");
            assert!(matches!(&rows[0].action, Action::Copy { .. }));
        }
    }
}

#[test]
fn provisional_file_rows_follow_new_query_and_clear_on_mode_change() {
    let mut search = Search::default();
    search.begin(Mode::Files, "rep", &[]);
    search.snapshot.rows = ["report.pdf", "report.txt", "other.pdf"]
        .into_iter()
        .map(|name| SearchResult {
            id: Some(name.to_owned()),
            source: ResultSource::FileName,
            title: name.to_owned(),
            subtitle: None,
            icon: None,
            score: 0,
            action: Action::Open {
                path: PathBuf::from("/tmp").join(name),
            },
        })
        .collect();
    search.begin(Mode::Files, ".pdf report", &[]);
    assert_eq!(search.snapshot.rows.len(), 1);
    assert_eq!(search.snapshot.rows[0].title, "report.pdf");
    search.begin(Mode::All, "report", &[]);
    assert!(search.snapshot.rows.is_empty());
}
