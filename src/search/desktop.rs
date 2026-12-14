//! Installed-application provider: indexes `.desktop` files once at startup and
//! fuzzy-matches the query against application names.

use std::path::Path;

use freedesktop_desktop_entry::{DesktopEntry, Iter, default_paths, get_languages_from_env};
use fuzzy_matcher::FuzzyMatcher;
use fuzzy_matcher::skim::SkimMatcherV2;

use super::{Action, Mode, ProviderId, ResultSource, SearchProvider, SearchRequest, SearchResult};

struct AppEntry {
    /// Stable identity for usage/dedup — the desktop-entry id, not the program.
    id: String,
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
        let desktops = current_desktops();
        let mut apps = Vec::new();

        for path in Iter::new(default_paths()) {
            let Ok(entry) = DesktopEntry::from_path(path, Some(locales.as_slice())) else {
                continue;
            };
            if !should_list(&entry, &desktops) {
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
                .map(|c| c.into_owned())
                .filter(|s| !s.trim().is_empty())
                .or_else(|| Some(format!("Application · {}", program)));

            apps.push(AppEntry {
                id: app_id(&entry),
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

/// The current desktop environments from `$XDG_CURRENT_DESKTOP` (a colon-
/// separated list, e.g. `GNOME` or `niri`), used to evaluate `OnlyShowIn` /
/// `NotShowIn`. Empty when the variable is unset.
/// Stable identity for usage ranking / browse dedup: the desktop-entry id
/// (e.g. `app:org.mozilla.firefox`), NOT the executable. Two entries that launch
/// the same binary — Firefox vs Firefox Private Browsing, or two profiles —
/// have distinct desktop ids and must stay distinct here.
fn app_id(entry: &DesktopEntry) -> String {
    format!("app:{}", entry.appid)
}

fn current_desktops() -> Vec<String> {
    std::env::var("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .split(':')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// Whether an executable named by `TryExec` can be found: an absolute/relative
/// path must exist as a file, a bare name must resolve on `$PATH`.
fn executable_exists(name: &str) -> bool {
    if name.contains('/') {
        return Path::new(name).is_file();
    }
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|dir| dir.join(name).is_file()))
        .unwrap_or(false)
}

/// Whether an application entry should be listed, per the desktop-entry spec's
/// visibility rules: it must be an `Application`, not `NoDisplay`, not `Hidden`
/// ("deleted"), allowed in the current desktop (`OnlyShowIn` / `NotShowIn` vs
/// `$XDG_CURRENT_DESKTOP`), and — when `TryExec` is set — have its probe binary
/// resolvable. The old loader only checked Type and NoDisplay.
fn should_list(entry: &DesktopEntry, current_desktops: &[String]) -> bool {
    if entry.type_() != Some("Application") || entry.no_display() || entry.hidden() {
        return false;
    }
    if let Some(only) = entry.only_show_in()
        && !only.iter().any(|d| current_desktops.iter().any(|c| c == d))
    {
        return false; // restricted to desktops we're not running
    }
    if let Some(not) = entry.not_show_in()
        && not.iter().any(|d| current_desktops.iter().any(|c| c == d))
    {
        return false; // explicitly excluded from the current desktop
    }
    if let Some(try_exec) = entry.try_exec()
        && !executable_exists(try_exec)
    {
        return false; // probe binary not installed
    }
    true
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
            id: Some(app.id.clone()),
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
    use super::{app_id, executable_exists, parse_program_args, should_list};
    use freedesktop_desktop_entry::DesktopEntry;

    #[test]
    fn id_is_desktop_id_not_executable() {
        // Same binary, different desktop entries → distinct ids for usage/dedup.
        let ff = entry_with(&["Type=Application", "Name=Firefox", "Exec=firefox"]);
        assert_eq!(app_id(&ff), "app:org.test.App");
        let private = DesktopEntry::from_str(
            "/apps/org.test.AppPrivate.desktop",
            "[Desktop Entry]\nType=Application\nName=Private\nExec=firefox\n",
            None::<&[&str]>,
        )
        .unwrap();
        assert_ne!(app_id(&ff), app_id(&private));
    }

    /// Build a minimal in-memory desktop entry with the given `Exec=` line.
    fn entry(exec: &str) -> DesktopEntry {
        entry_with(&["Type=Application", "Name=Test", &format!("Exec={exec}")])
    }

    /// Build an in-memory desktop entry from explicit `Key=Value` lines.
    fn entry_with(lines: &[&str]) -> DesktopEntry {
        let input = format!("[Desktop Entry]\n{}\n", lines.join("\n"));
        DesktopEntry::from_str("/apps/org.test.App.desktop", &input, None::<&[&str]>).unwrap()
    }

    #[test]
    fn lists_a_plain_application() {
        assert!(should_list(&entry("app"), &[]));
    }

    #[test]
    fn hidden_or_nodisplay_is_not_listed() {
        assert!(!should_list(
            &entry_with(&["Type=Application", "Name=T", "Exec=app", "Hidden=true"]),
            &[]
        ));
        assert!(!should_list(
            &entry_with(&["Type=Application", "Name=T", "Exec=app", "NoDisplay=true"]),
            &[]
        ));
    }

    #[test]
    fn only_show_in_gates_on_current_desktop() {
        let e = entry_with(&["Type=Application", "Name=T", "Exec=app", "OnlyShowIn=GNOME"]);
        assert!(should_list(&e, &["GNOME".to_string()]));
        assert!(!should_list(&e, &["niri".to_string()]));
        assert!(
            !should_list(&e, &[]),
            "OnlyShowIn hides when desktop unknown"
        );
    }

    #[test]
    fn not_show_in_excludes_current_desktop() {
        let e = entry_with(&["Type=Application", "Name=T", "Exec=app", "NotShowIn=KDE"]);
        assert!(!should_list(&e, &["KDE".to_string()]));
        assert!(should_list(&e, &["niri".to_string()]));
    }

    #[test]
    fn try_exec_missing_binary_hides_entry() {
        let e = entry_with(&[
            "Type=Application",
            "Name=T",
            "Exec=app",
            "TryExec=this-binary-does-not-exist-zzz",
        ]);
        assert!(!should_list(&e, &[]));
    }

    #[test]
    fn executable_exists_resolves_absolute_path() {
        let f = std::env::temp_dir().join(format!("hks-exec-{}", std::process::id()));
        std::fs::write(&f, b"x").unwrap();
        assert!(executable_exists(f.to_str().unwrap()));
        assert!(!executable_exists("/no/such/hks-binary-zzz"));
        let _ = std::fs::remove_file(&f);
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
