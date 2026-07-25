//! Recent items, shown by the `/r` command depending on the active mode:
//! - Apps: our own launch history (no system standard exists for recent apps).
//! - Files: the freedesktop `recently-used.xbel`, shared by GTK apps, so the
//!   list is populated system-wide, not only by what hks-shell opened.

use std::collections::HashSet;
use std::path::PathBuf;

use super::files::icon_for_ext;
use super::{Action, ResultSource, SearchResult};

const MAX_RECENT: usize = 20;

/// Record an activated result into the recent-apps history. Files are tracked
/// by the system list, so only `Launch` actions are recorded here.
pub fn record(result: &SearchResult) {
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

    // Each <bookmark href="file://…" visited="ISO" …> — ISO timestamps sort
    // chronologically as plain strings.
    let mut entries: Vec<(String, PathBuf)> = Vec::new();
    for chunk in text.split("<bookmark").skip(1) {
        let tag = &chunk[..chunk.find('>').unwrap_or(chunk.len())];
        let Some(href) = attr(tag, "href") else {
            continue;
        };
        let Some(uri) = href.strip_prefix("file://") else {
            continue;
        };
        let ts = attr(tag, "visited")
            .or_else(|| attr(tag, "modified"))
            .unwrap_or_default();
        entries.push((ts, PathBuf::from(percent_decode(uri))));
    }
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
            subtitle: path.parent().map(|d| d.display().to_string()),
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

/// Read `name="value"` from an XML start-tag body.
fn attr(tag: &str, name: &str) -> Option<String> {
    let key = format!("{name}=\"");
    let start = tag.find(&key)? + key.len();
    let end = tag[start..].find('"')? + start;
    Some(tag[start..end].to_string())
}

/// Decode `%XX` percent-escapes in a URI path.
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(byte) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
