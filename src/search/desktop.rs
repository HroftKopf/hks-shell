//! Installed-application provider: indexes `.desktop` files once at startup and
//! fuzzy-matches the query against application names.

use freedesktop_desktop_entry::{DesktopEntry, Iter, default_paths, get_languages_from_env};
use fuzzy_matcher::FuzzyMatcher;
use fuzzy_matcher::skim::SkimMatcherV2;

use super::{Action, Mode, ProviderId, ResultSource, SearchProvider, SearchRequest, SearchResult};

struct AppEntry {
    name: String,
    subtitle: Option<String>,
    icon: Option<String>,
    program: String,
    args: Vec<String>,
}

pub struct DesktopAppProvider {
    apps: Vec<AppEntry>,
    matcher: SkimMatcherV2,
}

impl DesktopAppProvider {
    /// Read and parse all `.desktop` files from the XDG data dirs once.
    pub fn load() -> Self {
        let locales = get_languages_from_env();
        let mut apps = Vec::new();

        for path in Iter::new(default_paths()) {
            let Ok(entry) = DesktopEntry::from_path(path, Some(locales.as_slice())) else {
                continue;
            };
            if entry.type_() != Some("Application") || entry.no_display() {
                continue;
            }
            let Some(name) = entry.name(&locales) else {
                continue;
            };
            let Some((program, args)) = parse_program_args(&entry) else {
                continue; // missing/blank/invalid Exec
            };

            let subtitle = entry
                .comment(&locales)
                .or_else(|| entry.generic_name(&locales))
                .map(|c| c.into_owned());

            apps.push(AppEntry {
                name: name.into_owned(),
                subtitle,
                icon: entry.icon().map(str::to_string),
                program,
                args,
            });
        }

        Self {
            apps,
            matcher: SkimMatcherV2::default(),
        }
    }
}

/// Split an entry's `Exec` into `(program, args)` using the desktop-entry
/// crate's spec-aware parser rather than a naive whitespace split: it honours a
/// quoted Exec string and the standard field codes (`%f %F %u %U %i %c %k`,
/// plus deprecated ones) instead of the old `split_whitespace().filter(!%)`,
/// which dropped every token merely starting with `%`. Launched without URIs,
/// so file/URL placeholders expand to nothing. Returns `None` when `Exec` is
/// missing, empty, or malformed (e.g. an unmatched quote).
///
/// (Per-argument quoting and `%%` escaping are a known TODO in the library, so
/// an argument containing spaces can still be split — but this is strictly more
/// correct than the hand-rolled version and defers the spec to the crate.)
fn parse_program_args(entry: &DesktopEntry) -> Option<(String, Vec<String>)> {
    let mut argv = entry.parse_exec().ok()?.into_iter();
    let program = argv.next()?;
    Some((program, argv.collect()))
}

impl DesktopAppProvider {
    /// Build a result row for `app` with the given match score.
    fn row(&self, app: &AppEntry, score: i64) -> SearchResult {
        SearchResult {
            // Stable identity for usage ranking: the launched program is stable
            // across localisations of the display name.
            id: Some(format!("app:{}", app.program)),
            source: ResultSource::App,
            title: app.name.clone(),
            subtitle: app.subtitle.clone(),
            icon: app.icon.clone(),
            score,
            action: Action::Launch {
                program: app.program.clone(),
                args: app.args.clone(),
            },
        }
    }
}

impl SearchProvider for DesktopAppProvider {
    fn id(&self) -> ProviderId {
        ProviderId::Apps
    }

    fn supports(&self, mode: Mode) -> bool {
        matches!(mode, Mode::Apps | Mode::All)
    }

    fn icon_names(&self) -> Vec<String> {
        self.apps.iter().filter_map(|a| a.icon.clone()).collect()
    }

    fn all(&self) -> Vec<SearchResult> {
        self.apps.iter().map(|app| self.row(app, 0)).collect()
    }

    fn search(&self, request: &SearchRequest) -> Vec<SearchResult> {
        let term = request.term.as_str();
        if term.is_empty() {
            return Vec::new();
        }
        self.apps
            .iter()
            .filter_map(|app| {
                self.matcher
                    .fuzzy_match(&app.name, term)
                    .map(|score| self.row(app, score))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::parse_program_args;
    use freedesktop_desktop_entry::DesktopEntry;

    /// Build a minimal in-memory desktop entry with the given `Exec=` line.
    fn entry(exec: &str) -> DesktopEntry {
        let input = format!("[Desktop Entry]\nType=Application\nName=Test\nExec={exec}\n");
        DesktopEntry::from_str("/apps/org.test.App.desktop", &input, None::<&[&str]>).unwrap()
    }

    #[test]
    fn drops_url_field_code() {
        let (program, args) = parse_program_args(&entry("firefox %U")).unwrap();
        assert_eq!(program, "firefox");
        assert!(args.is_empty(), "file/URL placeholders expand to nothing");
    }

    #[test]
    fn keeps_real_flags_and_drops_file_list() {
        let (program, args) = parse_program_args(&entry("nautilus --new-window %F")).unwrap();
        assert_eq!(program, "nautilus");
        assert_eq!(args, vec!["--new-window".to_string()]);
    }

    #[test]
    fn empty_exec_yields_none() {
        assert!(parse_program_args(&entry("")).is_none());
    }
}
