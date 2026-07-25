//! Search engine: a set of providers that turn a query string into ranked
//! results. Kept provider-generic so later sources (commands, files,
//! calculator, …) plug in without touching the launcher UI.

mod calc;
mod desktop;
mod files;
mod recent;

pub use desktop::DesktopAppProvider;
pub use files::FileProvider;
pub use recent::record;

use std::path::PathBuf;

/// The active search scope. The user switches it explicitly (Tab), Spotlight
/// style, instead of typing flags. New scopes slot in as new variants.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Default: fuzzy-match installed applications by name.
    Apps,
    /// Match files under `$HOME` by name (a leading `.ext` filters by extension).
    Files,
    /// Clipboard history (filtered by the query); Enter re-copies.
    Clipboard,
}

impl Mode {
    /// Cycle to the next scope (wraps around).
    pub fn next(self) -> Mode {
        match self {
            Mode::Apps => Mode::Files,
            Mode::Files => Mode::Clipboard,
            Mode::Clipboard => Mode::Apps,
        }
    }

    /// Fixed chip width per mode (logical px, spec).
    pub fn chip_width(self) -> f32 {
        match self {
            Mode::Apps => 62.0,
            Mode::Files => 58.0,
            Mode::Clipboard => 92.0,
        }
    }

    /// Index of the mode (drives the highlighted selector segment).
    pub fn index(self) -> usize {
        match self {
            Mode::Apps => 0,
            Mode::Files => 1,
            Mode::Clipboard => 2,
        }
    }

    /// Short label (currently unused by the UI; kept for logging/debug).
    #[allow(dead_code)]
    pub fn label(self) -> &'static str {
        match self {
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

/// A parsed query for a given [`Mode`]: the scope plus the terms to match.
/// Handed to every provider; each handles the variant it knows and ignores the
/// rest.
pub enum Query {
    Apps { term: String },
    /// `extension` (lowercase, no dot) filters to one extension when present.
    Files { extension: Option<String>, term: String },
}

impl Query {
    /// Build a query from the active mode and the raw text.
    pub fn build(mode: Mode, raw: &str) -> Query {
        let text = raw.trim();
        match mode {
            Mode::Apps => Query::Apps { term: text.to_string() },
            Mode::Files => {
                let (extension, term) = split_extension(text);
                Query::Files { extension, term }
            }
            // Clipboard results are built in the app (it owns the history), so
            // this variant never reaches the providers; keep the match total.
            Mode::Clipboard => Query::Apps { term: String::new() },
        }
    }

    /// Whether this query is specific enough to run — otherwise the launcher
    /// shows an empty list (an empty app term, or file mode with neither an
    /// extension nor a name, would match everything).
    fn wants_results(&self) -> bool {
        match self {
            Query::Apps { term } => !term.is_empty(),
            Query::Files { extension, term } => extension.is_some() || !term.is_empty(),
        }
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

/// A single result row.
#[derive(Clone)]
pub struct SearchResult {
    pub title: String,
    pub subtitle: Option<String>,
    /// Freedesktop icon name (or absolute path) for the row icon.
    pub icon: Option<String>,
    /// Higher = better match.
    pub score: i64,
    pub action: Action,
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

/// A source of results for a query.
pub trait SearchProvider {
    fn search(&self, query: &Query) -> Vec<SearchResult>;

    /// Every item this provider offers for `mode`, unfiltered (for `/all`).
    /// Default: nothing (providers that don't serve `mode` return empty).
    fn all(&self, _mode: Mode) -> Vec<SearchResult> {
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
    /// capped so a huge scope (e.g. every file) stays cheap to render.
    pub fn all(&self, mode: Mode) -> Vec<SearchResult> {
        let mut results: Vec<SearchResult> =
            self.providers.iter().flat_map(|p| p.all(mode)).collect();
        results.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
        results.truncate(150);
        results
    }

    /// Query all providers for the active mode and return the best results,
    /// highest score first.
    pub fn query(&self, mode: Mode, raw: &str) -> Vec<SearchResult> {
        let trimmed = raw.trim();

        // `/c <expr>`: calculator, works in any mode.
        if let Some(rest) = trimmed.strip_prefix("/c") {
            if rest.is_empty() || rest.starts_with(char::is_whitespace) {
                return calc::evaluate(rest.trim());
            }
        }

        // `/r` (or `/recent`): show recent items for the active mode instead of
        // searching. Returned pre-ordered (most recent first), so no re-sort.
        if trimmed == "/r" || trimmed == "/recent" {
            return match mode {
                Mode::Apps => recent::recent_apps(),
                Mode::Files => recent::recent_files(),
                Mode::Clipboard => Vec::new(),
            };
        }

        // `/all`: everything in the active scope (Clipboard is handled in `App`).
        if trimmed == "/all" {
            return self.all(mode);
        }

        let query = Query::build(mode, raw);
        if !query.wants_results() {
            return Vec::new();
        }
        let mut results: Vec<SearchResult> = self
            .providers
            .iter()
            .flat_map(|provider| provider.search(&query))
            .collect();
        results.sort_by(|a, b| b.score.cmp(&a.score));
        results.truncate(20);
        results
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
    Command { trigger: "/all", desc: "Show everything in this scope", zero_arg: true },
    Command { trigger: "/r", desc: "Recently used", zero_arg: true },
    Command { trigger: "/c", desc: "Calculator, e.g. /c 2*(3+4)", zero_arg: false },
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
            // Subtitles aren't drawn, so the description rides inline in the title.
            title: format!("{}  ·  {}", c.trigger, c.desc),
            subtitle: None,
            icon: Some("filetype:command".to_string()),
            score: 0,
            action: Action::Fill { text: format!("{} ", c.trigger) },
        })
        .collect();
    if rows.is_empty() { None } else { Some(rows) }
}
