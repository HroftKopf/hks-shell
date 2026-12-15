//! Installed-application provider: indexes `.desktop` files once at startup and
//! fuzzy-matches application names, generic names and keywords.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::launch::executable_exists;

use freedesktop_desktop_entry::{DesktopEntry, Iter, default_paths, get_languages_from_env};
use fuzzy_matcher::FuzzyMatcher;
use fuzzy_matcher::skim::SkimMatcherV2;

use super::{Action, Mode, ProviderId, ResultSource, SearchProvider, SearchRequest, SearchResult};

struct AppEntry {
    /// Stable identity for usage/dedup — the desktop-entry id, not the program.
    id: String,
    name: String,
    aliases: Vec<String>,
    subtitle: Option<String>,
    icon: Option<String>,
    action: Action,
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
        Self::load_from_paths(default_paths(), &locales, &desktops)
    }

    fn load_from_paths(
        paths: impl IntoIterator<Item = PathBuf>,
        locales: &[String],
        desktops: &[String],
    ) -> Self {
        let mut apps = Vec::new();
        let mut seen = HashSet::new();

        // XDG roots are ordered from highest to lowest priority. Reserve the
        // ID before checking visibility: a hidden override masks lower roots.
        for root in paths {
            for path in Iter::new(std::iter::once(root.clone())) {
                let Some(id) = desktop_id(&root, &path) else {
                    continue;
                };
                if !seen.insert(id.clone()) {
                    continue;
                }
                let Ok(mut entry) = DesktopEntry::from_path(path, Some(locales)) else {
                    continue;
                };
                entry.appid = id;
                if should_list(&entry, desktops)
                    && let Some(app) = AppEntry::from_desktop(&entry, locales)
                {
                    apps.push(app);
                }
            }
        }

        Self {
            apps,
            matcher: SkimMatcherV2::default(),
        }
    }
}

/// Keep the historical ID without the .desktop suffix; nested paths use dashes.
fn desktop_id(root: &Path, path: &Path) -> Option<String> {
    Some(
        path.strip_prefix(root)
            .ok()?
            .to_str()?
            .strip_suffix(".desktop")?
            .replace('/', "-"),
    )
}

impl AppEntry {
    fn from_desktop(entry: &DesktopEntry, locales: &[String]) -> Option<Self> {
        let name = entry.name(locales)?.into_owned();
        let (program, args) = parse_program_args(entry, &name)?;
        let aliases = entry
            .generic_name(locales)
            .into_iter()
            .chain(entry.keywords(locales).into_iter().flatten())
            .map(|value| value.into_owned())
            .filter(|value| !value.trim().is_empty())
            .collect();
        let subtitle = entry
            .comment(locales)
            .or_else(|| entry.generic_name(locales))
            .map(|c| c.into_owned())
            .filter(|s| !s.trim().is_empty())
            .or_else(|| Some(format!("Application · {program}")));

        Some(Self {
            id: app_id(entry),
            name,
            aliases,
            subtitle,
            icon: entry.icon().map(str::to_string),
            action: Action::Launch {
                program,
                args,
                terminal: entry.terminal(),
                working_dir: entry
                    .path()
                    .filter(|path| !path.is_empty())
                    .map(PathBuf::from),
            },
        })
    }
}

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
        && !executable_exists(try_exec.as_ref())
    {
        return false; // probe binary not installed
    }
    true
}

/// DesktopEntry has already decoded string escapes. Split quoted arguments
/// before expanding field codes, so a name or path with spaces stays one
/// argument. shlex only tokenizes, it never evaluates a shell command.
fn parse_program_args(entry: &DesktopEntry, name: &str) -> Option<(String, Vec<String>)> {
    let mut words = shlex::split(entry.exec()?)?.into_iter();
    let program = words.next()?.replace("%%", "%");
    if program.is_empty() || program.contains('=') {
        return None;
    }
    let mut args = Vec::new();
    for word in words {
        match word.as_str() {
            // No files or URIs are supplied when activating a search result.
            "%f" | "%F" | "%u" | "%U" | "%d" | "%D" | "%n" | "%N" | "%v" | "%m" => {}
            "%i" => {
                if let Some(icon) = entry.icon() {
                    args.extend(["--icon".to_string(), icon.to_string()]);
                }
            }
            _ if !word.contains('%') => args.push(word),
            _ => {
                let mut expanded = String::new();
                let mut chars = word.chars();
                while let Some(c) = chars.next() {
                    if c != '%' {
                        expanded.push(c);
                        continue;
                    }
                    match chars.next()? {
                        '%' => expanded.push('%'),
                        'c' => expanded.push_str(name),
                        'k' => expanded.push_str(&entry.path.to_string_lossy()),
                        'f' | 'u' | 'd' | 'n' | 'v' | 'm' => {}
                        _ => return None,
                    }
                }
                args.push(expanded);
            }
        }
    }
    Some((program, args))
}

impl DesktopAppProvider {
    /// Prefer a name match; fall back to generic names and individual keywords.
    fn score(&self, app: &AppEntry, term: &str) -> Option<i64> {
        self.matcher.fuzzy_match(&app.name, term).or_else(|| {
            app.aliases
                .iter()
                .filter_map(|alias| self.matcher.fuzzy_match(alias, term))
                .max()
                .map(|score| score.saturating_sub(12))
        })
    }

    /// Build a result row for `app` with the given match score.
    fn row(&self, app: &AppEntry, score: i64) -> SearchResult {
        SearchResult {
            id: Some(app.id.clone()),
            source: ResultSource::App,
            title: app.name.clone(),
            subtitle: app.subtitle.clone(),
            icon: app.icon.clone(),
            score,
            action: app.action.clone(),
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
            .filter_map(|app| self.score(app, term).map(|score| self.row(app, score)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
    fn higher_priority_entries_mask_lower_ones_even_when_hidden() {
        let base =
            std::env::temp_dir().join(format!("hks-desktop-priority-{}", std::process::id()));
        let user = base.join("user/applications");
        let system = base.join("system/applications");
        std::fs::create_dir_all(&user).unwrap();
        std::fs::create_dir_all(system.join("nested")).unwrap();
        let write = |path: &Path, body: &str| {
            std::fs::write(path, format!("[Desktop Entry]\n{body}\n")).unwrap();
        };
        write(
            &user.join("duplicate.desktop"),
            "Type=Application\nName=User\nExec=app",
        );
        write(
            &system.join("duplicate.desktop"),
            "Type=Application\nName=System\nExec=app",
        );
        write(&user.join("hidden.desktop"), "Hidden=true");
        write(
            &system.join("hidden.desktop"),
            "Type=Application\nName=Hidden system app\nExec=app",
        );
        write(
            &user.join("nested-example.desktop"),
            "Type=Application\nName=Nested override\nExec=app",
        );
        write(
            &system.join("nested/example.desktop"),
            "Type=Application\nName=Nested system app\nExec=app",
        );
        write(
            &system.join("distinct.desktop"),
            "Type=Application\nName=Distinct\nExec=app",
        );

        let provider = DesktopAppProvider::load_from_paths([user, system], &[], &[]);
        let mut names: Vec<_> = provider.apps.iter().map(|app| app.name.as_str()).collect();
        names.sort_unstable();
        let _ = std::fs::remove_dir_all(&base);
        assert_eq!(names, ["Distinct", "Nested override", "User"]);
    }

    #[test]
    fn searches_generic_names_and_individual_keywords() {
        let item = entry_with(&[
            "Type=Application",
            "Name=Firefox",
            "Exec=firefox",
            "GenericName=Web Browser",
            "Keywords=internet;navigation;",
        ]);
        let app = AppEntry::from_desktop(&item, &[]).unwrap();
        let provider = DesktopAppProvider {
            apps: Vec::new(),
            matcher: SkimMatcherV2::default(),
        };
        assert_eq!(
            provider.score(&app, "Firefox"),
            provider.matcher.fuzzy_match("Firefox", "Firefox")
        );
        assert!(provider.score(&app, "browser").is_some());
        assert!(provider.score(&app, "internet").is_some());
        assert!(provider.score(&app, "navigation").is_some());
        assert!(provider.score(&app, "zzzz").is_none());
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
    fn try_exec_requires_execute_permission() {
        use std::os::unix::fs::PermissionsExt;
        let f = std::env::temp_dir().join(format!("hks-exec-{}", std::process::id()));
        std::fs::write(&f, b"x").unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(!executable_exists(f.as_os_str()));
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(executable_exists(f.as_os_str()));
        let _ = std::fs::remove_file(&f);
    }

    #[test]
    fn terminal_is_opt_in_and_keeps_quoted_arguments() {
        for (key, expected) in [
            ("Terminal=true", true),
            ("Terminal=false", false),
            ("", false),
        ] {
            let item = entry_with(&[
                "Type=Application",
                "Name=Two Words",
                "Icon=my-icon",
                key,
                r#"Exec="/path with space/tool" "a b" "" %i %c %k 100%% %F"#,
            ]);
            let app = AppEntry::from_desktop(&item, &[]).unwrap();
            let Action::Launch {
                program,
                args,
                terminal,
                ..
            } = app.action
            else {
                panic!()
            };
            assert_eq!(terminal, expected);
            assert_eq!(program, "/path with space/tool");
            assert_eq!(
                args,
                [
                    "a b",
                    "",
                    "--icon",
                    "my-icon",
                    "Two Words",
                    "/apps/org.test.App.desktop",
                    "100%"
                ]
            );
        }
    }

    #[test]
    fn desktop_working_directory_is_preserved() {
        let item = entry_with(&[
            "Type=Application",
            "Name=Test",
            "Exec=app",
            "Path=/some directory",
        ]);
        let app = AppEntry::from_desktop(&item, &[]).unwrap();
        assert!(matches!(
            app.action,
            Action::Launch { working_dir: Some(path), .. } if path == Path::new("/some directory")
        ));
    }

    #[test]
    fn malformed_exec_is_ignored() {
        for line in [
            r#"app "unterminated"#,
            "app %Z",
            "BAD=value app",
            r#""" --something"#,
        ] {
            assert!(parse_program_args(&entry(line), "Test").is_none());
        }
    }

    #[test]
    fn drops_url_field_code() {
        let (program, args) = parse_program_args(&entry("firefox %U"), "Test").unwrap();
        assert_eq!(program, "firefox");
        assert!(args.is_empty(), "file/URL placeholders expand to nothing");
    }

    #[test]
    fn keeps_real_flags_and_drops_file_list() {
        let (program, args) =
            parse_program_args(&entry("nautilus --new-window %F"), "Test").unwrap();
        assert_eq!(program, "nautilus");
        assert_eq!(args, vec!["--new-window".to_string()]);
    }

    #[test]
    fn empty_exec_yields_none() {
        assert!(parse_program_args(&entry(""), "Test").is_none());
    }
}
