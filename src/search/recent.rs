//! Recent items, shown by the `/r` command depending on the active mode:
//! - Apps: our own launch history (no system standard exists for recent apps).
//! - Files: the freedesktop `recently-used.xbel`, shared by GTK apps, so the
//!   list is populated system-wide, not only by what hks-shell opened.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use percent_encoding::percent_decode_str;
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;

use super::files::icon_for_ext;
use super::{Action, ResultSource, SearchResult};

const MAX_RECENT: usize = 20;

/// Store only desktop IDs. Reopening an item always uses the current Exec,
/// Terminal and icon from the catalogue, never a command copied from disk.
pub fn record(result: &SearchResult) {
    if result.source != ResultSource::App {
        return;
    }
    let (Some(id), Some(path)) = (&result.id, apps_history_path()) else {
        return;
    };
    if id.contains(['\n', '\r', '\t']) {
        return;
    }
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let lines = std::iter::once(id.as_str())
        .chain(text.lines().filter(|line| !matches_app(line, result)))
        .take(MAX_RECENT)
        .collect::<Vec<_>>();
    if let Err(error) = write_history(&path, &lines.join("\n")) {
        eprintln!("hks-shell: could not save recent apps: {error}");
    }
}

fn write_history(path: &Path, text: &str) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("missing parent"))?;
    std::fs::create_dir_all(parent)?;
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    let mut file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&tmp)?;
    let result = (|| {
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&tmp, path)?;
        std::fs::File::open(parent)?.sync_all()
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

fn matches_app(line: &str, row: &SearchResult) -> bool {
    if row.source != ResultSource::App {
        return false;
    }
    if !line.contains('\t') {
        return row.id.as_deref() == Some(line);
    }
    // Older versions saved tab-separated program, title, icon, subtitle, args.
    // Match the installed entry, including its arguments for profile variants.
    let mut fields = line.split('\t');
    matches!(&row.action, Action::Launch { program, args, .. }
        if fields.next() == Some(program.as_str())
        && fields.next() == Some(row.title.as_str())
        && fields.skip(2).eq(args.iter().map(String::as_str)))
}

pub fn recent_apps_capped(catalogue: &[SearchResult], n: usize) -> Vec<SearchResult> {
    let Some(path) = apps_history_path() else {
        return Vec::new();
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    resolve_recent(&text, catalogue, n)
}

fn resolve_recent(text: &str, catalogue: &[SearchResult], n: usize) -> Vec<SearchResult> {
    let mut seen = HashSet::new();
    text.lines()
        .take(MAX_RECENT)
        .filter_map(|line| catalogue.iter().find(|row| matches_app(line, row)))
        .filter(|row| seen.insert(row.id.as_deref()))
        .take(n)
        .cloned()
        .collect()
}

/// Recently opened files from `recently-used.xbel`, most recent first, skipping
/// entries whose file no longer exists.
pub fn recent_files_capped(n: usize) -> Vec<SearchResult> {
    if n == 0 {
        return Vec::new();
    }
    let Some(path) = xbel_path() else {
        return Vec::new();
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };

    // Each <bookmark href="file://…" visited="ISO" …>. ISO timestamps sort
    // chronologically as plain strings.
    let mut entries = parse_bookmarks(&text);
    entries.sort_by(|a, b| b.0.cmp(&a.0));

    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (_, path) in entries {
        if !path.is_file() || !seen.insert(path.clone()) {
            continue;
        }
        let Some(name) = path.file_name().map(|s| s.to_string_lossy().into_owned()) else {
            continue;
        };
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        out.push(SearchResult {
            id: Some(format!("file:{}", path.display())),
            source: ResultSource::FileName,
            title: name,
            subtitle: Some(super::files::file_details(&path, &ext)),
            icon: Some(icon_for_ext(&ext).to_string()),
            score: 0,
            action: Action::Open { path },
        });
        if out.len() >= n.min(MAX_RECENT) {
            break;
        }
    }
    out
}

fn apps_history_path() -> Option<PathBuf> {
    state_dir().map(|d| d.join("recent-apps"))
}

fn state_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
        .map(|d| d.join("hks-shell"))
}

fn xbel_path() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .map(|d| d.join("recently-used.xbel"))
}

/// Parse the `<bookmark>` entries of a `recently-used.xbel` document into
/// `(timestamp, path)` pairs. Uses a real XML reader so attribute values are
/// entity-unescaped (`&amp;` etc.) and a `>` inside a value can't truncate the
/// tag. Tolerant: a malformed point stops the walk but keeps what was collected.
fn parse_bookmarks(text: &str) -> Vec<(String, PathBuf)> {
    let mut reader = Reader::from_str(text);
    // Recover as many bookmarks as possible from a slightly off file.
    reader.config_mut().check_end_names = false;

    let mut entries: Vec<(String, PathBuf)> = Vec::new();
    loop {
        match reader.read_event() {
            Ok(Event::Eof) => break,
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) if e.name().as_ref() == b"bookmark" => {
                if let Some(pair) = bookmark_entry(&e) {
                    entries.push(pair);
                }
            }
            Err(_) => break,
            _ => {}
        }
    }
    entries
}

/// Extract the `(timestamp, path)` of one `<bookmark>` start tag: the `href`
/// (a `file://` URI) and the `visited` (else `modified`) attribute.
fn bookmark_entry(e: &BytesStart) -> Option<(String, PathBuf)> {
    let mut href = None;
    let mut visited = None;
    let mut modified = None;
    for attr in e.attributes().flatten() {
        let value = || {
            attr.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .ok()
                .map(|v| v.into_owned())
        };
        match attr.key.as_ref() {
            b"href" => href = value(),
            b"visited" => visited = value(),
            b"modified" => modified = value(),
            _ => {}
        }
    }
    let path = file_uri_to_path(&href?)?;
    Some((visited.or(modified).unwrap_or_default(), path))
}

/// Convert a `file://` URI to a local path: drop the scheme and any authority
/// (`file:///p` or `file://host/p`), then percent-decode the path. Decoding is
/// byte-wise so non-UTF-8 filenames survive intact on Unix.
fn file_uri_to_path(href: &str) -> Option<PathBuf> {
    let rest = href.strip_prefix("file://")?;
    let path_part = rest.get(rest.find('/')?..)?;
    let decoded = percent_decode_str(path_part).collect::<Vec<u8>>();
    Some(PathBuf::from(OsStr::from_bytes(&decoded)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_replaces_previous_contents() {
        let dir = std::env::temp_dir().join(format!("hks-recent-test-{}", std::process::id()));
        let path = dir.join("recent-apps");
        write_history(&path, "app:first").unwrap();
        write_history(&path, "app:second").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "app:second");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn recent_ids_and_legacy_profiles_resolve_current_terminal_setting() {
        let app = |id: &str, profile: &str, terminal| SearchResult {
            id: Some(format!("app:{id}")),
            source: ResultSource::App,
            title: "Editor".into(),
            icon: None,
            subtitle: None,
            score: 0,
            action: Action::Launch {
                program: "editor".into(),
                args: vec![profile.into()],
                terminal,
                working_dir: None,
            },
        };
        let catalogue = [app("gui", "--gui", false), app("tui", "--tui", true)];
        let history = "app:uninstalled\neditor\tEditor\t\t\t--tui\napp:tui\napp:gui";
        let rows = resolve_recent(history, &catalogue, 2);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].id.as_deref(), Some("app:tui"));
        assert!(matches!(
            rows[0].action,
            Action::Launch { terminal: true, .. }
        ));
        assert_eq!(rows[1].id.as_deref(), Some("app:gui"));
        assert_eq!(resolve_recent(history, &catalogue, 1).len(), 1);
        assert!(resolve_recent("editor\tEditor\t\t\t--injected", &catalogue, 1).is_empty());
    }

    #[test]
    fn parses_hrefs_timestamps_and_order_source() {
        let xbel = r#"<?xml version="1.0"?>
<xbel version="1.0">
  <bookmark href="file:///home/u/report.pdf" visited="2026-08-01T10:00:00Z"/>
  <bookmark href="file:///home/u/notes.txt" modified="2026-07-01T09:00:00Z"/>
</xbel>"#;
        let got = parse_bookmarks(xbel);
        assert_eq!(
            got,
            vec![
                (
                    "2026-08-01T10:00:00Z".to_string(),
                    PathBuf::from("/home/u/report.pdf")
                ),
                // Falls back to `modified` when `visited` is absent.
                (
                    "2026-07-01T09:00:00Z".to_string(),
                    PathBuf::from("/home/u/notes.txt")
                ),
            ]
        );
    }

    #[test]
    fn decodes_xml_entities_and_percent_escapes() {
        // `&amp;` (XML) wrapping `%20`/`%26` (URI) — the old string parser left
        // both raw and produced the wrong path.
        let xbel =
            r#"<xbel><bookmark href="file:///home/u/a%20&amp;%20b.txt" visited="t"/></xbel>"#;
        let got = parse_bookmarks(xbel);
        assert_eq!(
            got,
            vec![("t".to_string(), PathBuf::from("/home/u/a & b.txt"))]
        );
    }

    #[test]
    fn strips_localhost_authority() {
        let xbel = r#"<xbel><bookmark href="file://localhost/etc/hosts" visited="t"/></xbel>"#;
        let got = parse_bookmarks(xbel);
        assert_eq!(got, vec![("t".to_string(), PathBuf::from("/etc/hosts"))]);
    }

    #[test]
    fn skips_non_file_uris() {
        let xbel = r#"<xbel><bookmark href="http://example.com/x" visited="t"/></xbel>"#;
        assert!(parse_bookmarks(xbel).is_empty());
    }
}
