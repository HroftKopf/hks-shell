//! Recent items, shown by the `/r` command depending on the active mode:
//! - Apps: our own launch history (no system standard exists for recent apps).
//! - Files: the freedesktop `recently-used.xbel`, shared by GTK apps, so the
//!   list is populated system-wide, not only by what hks-shell opened.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;

use percent_encoding::percent_decode_str;
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;

use super::files::icon_for_ext;
use super::{Action, ResultSource, SearchResult};

const MAX_RECENT: usize = 20;

/// Record an activated result into the recent-apps history. Files are tracked
/// by the system list, so only `Launch` actions are recorded here.
pub fn record(result: &SearchResult) {
    // Built-in actions are resolved afresh by their provider, not stored as
    // executable paths that could point at an obsolete checkout after install.
    if result.source == ResultSource::Settings {
        return;
    }
    let Action::Launch { program, args } = &result.action else {
        return;
    };
    let Some(path) = apps_history_path() else {
        return;
    };
    // Tab-separated: program, title, icon, subtitle, then args.
    let mut fields = vec![
        program.clone(),
        result.title.clone(),
        result.icon.clone().unwrap_or_default(),
        result.subtitle.clone().unwrap_or_default(),
    ];
    fields.extend(args.iter().cloned());
    let line = fields.join("\t");

    // Move-to-front, dedup by program, cap.
    let mut lines: Vec<String> = std::fs::read_to_string(&path)
        .map(|t| t.lines().map(str::to_string).collect())
        .unwrap_or_default();
    lines.retain(|l| l.split('\t').next() != Some(program.as_str()));
    lines.insert(0, line);
    lines.truncate(MAX_RECENT);

    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&path, lines.join("\n"));
}

/// Recently launched apps, most recent first.
pub fn recent_apps() -> Vec<SearchResult> {
    let Some(path) = apps_history_path() else {
        return none("No recent apps");
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return none("No recent apps");
    };

    let mut out = Vec::new();
    for line in text.lines() {
        let mut f = line.split('\t');
        let (Some(program), Some(title)) = (f.next(), f.next()) else {
            continue;
        };
        let icon = f.next().unwrap_or("");
        let subtitle = f.next().unwrap_or("");
        let args: Vec<String> = f.map(str::to_string).collect();
        out.push(SearchResult {
            id: Some(format!("app:{program}")),
            source: ResultSource::App,
            title: title.to_string(),
            subtitle: (!subtitle.is_empty()).then(|| subtitle.to_string()),
            icon: (!icon.is_empty()).then(|| icon.to_string()),
            score: 0,
            action: Action::Launch {
                program: program.to_string(),
                args,
            },
        });
    }
    if out.is_empty() {
        return none("No recent apps");
    }
    out
}

/// Recently opened files from `recently-used.xbel`, most recent first, skipping
/// entries whose file no longer exists.
pub fn recent_files() -> Vec<SearchResult> {
    let Some(path) = xbel_path() else {
        return none("No recent files");
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return none("No recent files");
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
        if out.len() >= MAX_RECENT {
            break;
        }
    }
    if out.is_empty() {
        return none("No recent files");
    }
    out
}

/// Recently launched apps, capped to `n` (for the All browse mix). Empty (no
/// informational row) when there's nothing, so the mix stays clean.
pub fn recent_apps_capped(n: usize) -> Vec<SearchResult> {
    let mut v = recent_apps();
    v.retain(|r| !matches!(r.action, Action::None));
    v.truncate(n);
    v
}

/// Recently opened files, capped to `n` (for the All browse mix). Empty when
/// there's nothing.
pub fn recent_files_capped(n: usize) -> Vec<SearchResult> {
    let mut v = recent_files();
    v.retain(|r| !matches!(r.action, Action::None));
    v.truncate(n);
    v
}

/// A single informational row when there's nothing to show.
fn none(message: &str) -> Vec<SearchResult> {
    vec![SearchResult::info(message, Some("filetype:document"))]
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
        let value = || attr.unescape_value().ok().map(|v| v.into_owned());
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
