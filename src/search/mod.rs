//! Search engine: a set of providers that turn a query string into ranked
//! results. Kept provider-generic so later sources (commands, files,
//! calculator, …) plug in without touching the launcher UI.

mod calc;
mod desktop;
mod files;
mod ranking;
mod recent;

pub use desktop::DesktopAppProvider;
pub use files::FileProvider;
pub use recent::record;

use crate::clipboard;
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

/// A parsed query handed to every provider. Providers key off `mode`/`term`
/// (and, from Stage 4, `directory_scope`) and ignore what they don't serve.
/// Replaces the old per-mode `Query` enum so a single request can fan out to
/// several providers at once (the All mode).
pub struct SearchRequest {
    pub mode: Mode,
    /// The raw input, untrimmed (kept for context; most providers use `term`).
    pub raw: String,
    /// The cleaned search term: the `.ext` filter (and, later, the `in:` scope)
    /// stripped out.
    pub term: String,
    /// `.ext` extension filter for file matching (lowercase, no dot).
    pub extension: Option<String>,
    /// Directory scope from `in:…` (Stage 4); `None` = the whole index.
    pub directory_scope: Option<PathBuf>,
    /// True when the input is empty — providers may return a browse listing.
    pub browse: bool,
}

impl SearchRequest {
    /// Build a request from the active mode and the raw text.
    pub fn build(mode: Mode, raw: &str) -> SearchRequest {
        let text = raw.trim();
        // Only file-serving scopes interpret a leading `.ext` as a filter; an
        // app query starting with a dot is just a literal term.
        let (extension, term) = match mode {
            Mode::Files | Mode::All => split_extension(text),
            _ => (None, text.to_string()),
        };
        SearchRequest {
            mode,
            raw: raw.to_string(),
            term,
            extension,
            directory_scope: None,
            browse: text.is_empty(),
        }
    }

    /// Whether this request is specific enough to run a normal search —
    /// otherwise the caller shows a browse listing or an empty list (an empty
    /// term with no extension filter would match everything).
    fn wants_results(&self) -> bool {
        !self.term.is_empty() || self.extension.is_some()
    }
}

/// If `body` starts with a `.ext` token, split it into `(extension, rest)`;
/// otherwise `(None, body)`. The extension is lowercased and dot-stripped.
fn split_extension(body: &str) -> (Option<String>, String) {
    let body = body.trim();
    if let Some(rest) = body.strip_prefix('.') {
        let mut parts = rest.splitn(2, char::is_whitespace);
        let ext = parts.next().unwrap_or("");
        let term = parts.next().unwrap_or("").trim().to_string();
        if !ext.is_empty() {
            return (Some(ext.to_ascii_lowercase()), term);
        }
    }
    (None, body.to_string())
}

/// Which provider/source produced a result. Drives the kind label on the right
/// and (later) how ranking and the usage store treat the row. Renderer/behaviour
/// keys off this, never off the `icon`/`title` strings.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ResultSource {
    App,
    FileName,
    FileContent,
    Clipboard,
    Calculator,
    DirectorySuggestion,
    /// A bare `/command` palette suggestion (autocompletes via `Action::Fill`).
    Command,
    /// Reserved for a future `SettingsProvider` (see docs / TODO). Already routed
    /// through ranking + the renderer so registering the provider needs no core
    /// changes.
    Settings,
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
}

/// What happens when a result is activated (Enter).
#[derive(Clone)]
pub enum Action {
    /// Spawn a program detached from the shell.
    Launch { program: String, args: Vec<String> },
    /// Open a file with its default handler (`xdg-open`).
    Open { path: PathBuf },
    /// Copy text to the Wayland clipboard (`wl-copy`).
    Copy { text: String },
    /// Replace the query with `text` instead of launching — used by the command
    /// palette so a suggestion autocompletes into the input (handled in `App`).
    Fill { text: String },
    /// No-op: an informational row (e.g. "Indexing…") that can't be activated.
    None,
}

impl Action {
    pub fn run(&self) {
        match self {
            Action::Launch { program, args } => {
                // Detached: the launched app outlives the launcher process.
                if let Err(err) = std::process::Command::new(program).args(args).spawn() {
                    eprintln!("failed to launch {program}: {err}");
                }
            }
            Action::Open { path } => {
                if let Err(err) = std::process::Command::new("xdg-open").arg(path).spawn() {
                    eprintln!("failed to open {}: {err}", path.display());
                }
            }
            Action::Copy { text } => crate::clipboard::set(text),
            // Handled by the launcher before `run` (fills the query); no-op here.
            Action::Fill { .. } => {}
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
    #[allow(dead_code)] // reserved for the future SettingsProvider (see docs)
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
}

impl Search {
    pub fn new() -> Self {
        Self {
            providers: vec![
                Box::new(DesktopAppProvider::load()),
                Box::new(FileProvider::new()),
            ],
        }
    }

    /// All icon names across providers, for pre-warming the icon cache.
    pub fn icon_names(&self) -> Vec<String> {
        self.providers.iter().flat_map(|p| p.icon_names()).collect()
    }

    /// Everything available in `mode` (the `/all` command), name-sorted and
    /// capped so a huge scope (e.g. every file) stays cheap to render. Clipboard
    /// history is owned by `App`, so it's passed in for the All scope.
    pub fn all(&self, mode: Mode, clipboard: &[String]) -> Vec<SearchResult> {
        let mut results: Vec<SearchResult> = self
            .providers
            .iter()
            .filter(|p| p.supports(mode))
            .flat_map(|p| p.all())
            .collect();
        if matches!(mode, Mode::All) {
            results.extend(clipboard::matches(clipboard, "", 20));
        }
        results.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
        results.truncate(150);
        results
    }

    /// Query all providers that serve `mode` and return the best results. For
    /// the All scope the clipboard snapshot joins the fan-out so its matches
    /// participate in the combined ranking.
    pub fn query(&self, mode: Mode, raw: &str, clipboard: &[String]) -> Vec<SearchResult> {
        let trimmed = raw.trim();

        // `/c <expr>`: calculator, works in any mode.
        if let Some(rest) = trimmed.strip_prefix("/c") {
            if rest.is_empty() || rest.starts_with(char::is_whitespace) {
                return calc::evaluate(rest.trim());
            }
        }

        // `/r` (or `/recent`): recent items for the active mode. Pre-ordered
        // (most recent first), so no re-sort.
        if trimmed == "/r" || trimmed == "/recent" {
            return match mode {
                Mode::Apps => recent::recent_apps(),
                Mode::Files => recent::recent_files(),
                Mode::All => {
                    let mut v = recent::recent_apps_capped(8);
                    v.extend(recent::recent_files_capped(8));
                    v
                }
                Mode::Clipboard => Vec::new(),
            };
        }

        // `/all`: everything in the active scope (Clipboard is handled in `App`).
        if trimmed == "/all" {
            return self.all(mode, clipboard);
        }

        let request = SearchRequest::build(mode, raw);
        if !request.wants_results() {
            return Vec::new();
        }
        // Fan out to every provider that serves this mode (one provider for a
        // scoped mode; all of them for All), then rank the combined list.
        let mut results: Vec<SearchResult> = self
            .providers
            .iter()
            .filter(|provider| provider.supports(mode))
            .flat_map(|provider| provider.search(&request))
            .collect();
        // In the All scope, clipboard matches join the same ranked list.
        if matches!(mode, Mode::All) {
            results.extend(clipboard::matches(clipboard, &request.term, 5));
        }
        ranking::combine(results, &request)
    }

    /// Empty-query browse listing: a compact, useful set shown the moment the
    /// launcher opens (not the same as `/all`). Clipboard is owned by `App` and
    /// passed in. `Mode::Clipboard` browses via `App` directly, not here.
    pub fn browse(&self, mode: Mode, clipboard: &[String]) -> Vec<SearchResult> {
        match mode {
            Mode::Apps => recent::recent_apps(),
            Mode::Files => recent::recent_files(),
            Mode::All => {
                // A personal mix: recent apps + recent files + a few clips.
                let mut out = recent::recent_apps_capped(6);
                out.extend(recent::recent_files_capped(6));
                out.extend(clipboard::matches(clipboard, "", 3));
                out.retain(|r| r.source != ResultSource::Informational);
                if out.is_empty() {
                    out.push(SearchResult::info("Start typing to search", None));
                }
                out.truncate(15);
                out
            }
            // Clipboard browse is produced by `App` (owns the history).
            Mode::Clipboard => Vec::new(),
        }
    }
}

/// A slash-command shown in the palette. `trigger` includes the leading slash;
/// `zero_arg` = runs on its own (so typing it exactly executes rather than
/// showing the palette), otherwise it expects an argument (e.g. `/c 2+2`).
struct Command {
    trigger: &'static str,
    desc: &'static str,
    zero_arg: bool,
}

const COMMANDS: &[Command] = &[
    Command {
        trigger: "/all",
        desc: "Show everything in this scope",
        zero_arg: true,
    },
    Command {
        trigger: "/r",
        desc: "Recently used",
        zero_arg: true,
    },
    Command {
        trigger: "/c",
        desc: "Calculator, e.g. /c 2*(3+4)",
        zero_arg: false,
    },
];

/// While the user is typing a bare `/command` (no argument yet), list the
/// matching commands as suggestion rows (Enter/click autocompletes via
/// [`Action::Fill`]). Returns `None` once an argument is added or the input is a
/// complete self-sufficient command (so it executes instead of showing hints).
pub fn command_palette(raw: &str) -> Option<Vec<SearchResult>> {
    let body = raw.trim().strip_prefix('/')?;
    // Only a bare command word (letters) — once a space/arg appears, let the
    // executor handle it (e.g. `/c 2+2`).
    if !body.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    // An exact, self-sufficient command should run, not re-show the palette.
    let exact_zero_arg = COMMANDS
        .iter()
        .any(|c| c.zero_arg && &c.trigger[1..] == body)
        || body == "recent"; // alias of /r
    if exact_zero_arg {
        return None;
    }
    let rows: Vec<SearchResult> = COMMANDS
        .iter()
        .filter(|c| c.trigger[1..].starts_with(body))
        .map(|c| SearchResult {
            id: None,
            source: ResultSource::Command,
            // Subtitles aren't drawn, so the description rides inline in the title.
            title: format!("{}  ·  {}", c.trigger, c.desc),
            subtitle: None,
            icon: Some("filetype:command".to_string()),
            score: 0,
            action: Action::Fill {
                text: format!("{} ", c.trigger),
            },
        })
        .collect();
    if rows.is_empty() { None } else { Some(rows) }
}
