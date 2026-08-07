//! Query parsing: turns the raw launcher text into a structured [`SearchRequest`]
//! — the optional `in:<dir>` directory scope, the `.ext` filter, and the clean
//! fuzzy term. Kept pure (no filesystem access) and unit-tested; existence of a
//! scope directory is checked later against the file index, not here.

use std::path::{Component, Path, PathBuf};

use super::Mode;

/// Directory-scope state parsed from a leading `in:` token.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub enum Scope {
    /// No `in:` token in the query.
    #[default]
    None,
    /// The scope path is still being typed (`in:Pro`, nothing committed after
    /// it) — the file provider offers directory suggestions instead of file
    /// matches. The string is the raw partial, for matching against the index.
    Suggest(String),
    /// A committed scope (`in:Projects <term>`): resolved to an absolute,
    /// lexically-normalised path. Whether it actually exists is decided against
    /// the directory index by the provider.
    In(PathBuf),
}

/// A parsed query handed to every provider. Providers key off `mode`/`term`/
/// `scope` and ignore what they don't serve. Replaces the old per-mode `Query`
/// enum so a single request can fan out to several providers at once (All mode).
// `mode`, `raw` and `browse` are part of the request model providers may key
// off, but the current provider set only reads `term`/`extension`/`scope`; keep
// them for context and future providers rather than dropping fields.
#[allow(dead_code)]
pub struct SearchRequest {
    pub mode: Mode,
    /// The raw input, untrimmed (kept for context; most providers use `term`).
    pub raw: String,
    /// The cleaned search term: the `in:` scope and `.ext` filter stripped out.
    pub term: String,
    /// `.ext` extension filter for file matching (lowercase, no dot).
    pub extension: Option<String>,
    /// Directory scope parsed from a leading `in:…` token.
    pub scope: Scope,
    /// True when the input is empty — providers may return a browse listing.
    pub browse: bool,
}

impl SearchRequest {
    /// Build a request from the active mode and the raw text.
    pub fn build(mode: Mode, raw: &str) -> SearchRequest {
        let text = raw.trim();
        // Only file-searching scopes interpret `in:` and a leading `.ext`; in an
        // app/clipboard query those are just literal characters.
        let file_mode = matches!(mode, Mode::Files | Mode::All);
        let (scope, after_scope) = if file_mode {
            parse_scope(text)
        } else {
            (Scope::None, text.to_string())
        };
        let (extension, term) = if file_mode {
            split_extension(&after_scope)
        } else {
            (None, after_scope)
        };
        SearchRequest {
            mode,
            raw: raw.to_string(),
            term,
            extension,
            scope,
            browse: text.is_empty(),
        }
    }

    /// Whether this request is specific enough to run a normal search —
    /// otherwise the caller shows a browse listing or an empty list (an empty
    /// term with no filter/scope would match everything).
    pub fn wants_results(&self) -> bool {
        !self.term.is_empty() || self.extension.is_some() || !matches!(self.scope, Scope::None)
    }
}

/// Split a leading `in:<dir>` token off `text`, returning the parsed scope and
/// the remaining text (the `.ext`/term part). No `in:` prefix → `(None, text)`.
///
/// The scope path may be quoted to include spaces (`in:"My Projects/x" term`).
/// While the path is still being typed (no terminating space or closing quote)
/// it becomes [`Scope::Suggest`] so the provider can offer directory completions.
fn parse_scope(text: &str) -> (Scope, String) {
    let Some(after) = text.strip_prefix("in:") else {
        return (Scope::None, text.to_string());
    };

    // (raw path string, remainder after it, whether the path token was terminated)
    let (raw_path, rest, terminated) = if let Some(quoted) = after.strip_prefix('"') {
        match quoted.find('"') {
            Some(end) => (
                quoted[..end].to_string(),
                quoted[end + 1..].trim_start().to_string(),
                true,
            ),
            // Unterminated quote: still typing the path (graceful, no panic).
            None => (quoted.to_string(), String::new(), false),
        }
    } else {
        match after.find(char::is_whitespace) {
            Some(sp) => (
                after[..sp].to_string(),
                after[sp..].trim_start().to_string(),
                true,
            ),
            None => (after.to_string(), String::new(), false),
        }
    };

    if !terminated {
        // No space/closing quote yet → the user is still typing the directory.
        return (Scope::Suggest(raw_path), String::new());
    }
    if raw_path.is_empty() {
        // `in: term` / `in:"" term` — an empty scope is just no scope.
        return (Scope::None, rest);
    }
    (Scope::In(resolve_scope(&raw_path)), rest)
}

/// Resolve a raw scope string to an absolute, lexically-normalised path.
/// `~`/`~/x` → `$HOME`; a relative path → under `$HOME`; an absolute path is
/// kept as-is. No filesystem access and no symlink resolution (`canonicalize`
/// would touch disk and fail on paths that don't exist or aren't reachable).
/// Shared with the file provider's directory completion.
pub(super) fn resolve_scope(raw: &str) -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let expanded: PathBuf = if raw == "~" {
        home.clone().unwrap_or_default()
    } else if let Some(rest) = raw.strip_prefix("~/") {
        match &home {
            Some(h) => h.join(rest),
            None => PathBuf::from(rest),
        }
    } else {
        let p = PathBuf::from(raw);
        if p.is_absolute() {
            p
        } else {
            match &home {
                Some(h) => h.join(&p),
                None => p,
            }
        }
    };
    normalize(&expanded)
}

/// Lexically normalise a path: drop `.` components and resolve `..` against the
/// preceding component. Purely textual — never touches the filesystem.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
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

#[cfg(test)]
mod tests {
    use super::*;

    fn home() -> PathBuf {
        PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
    }

    #[test]
    fn plain_query_has_no_scope() {
        let r = SearchRequest::build(Mode::Files, "renderer");
        assert_eq!(r.scope, Scope::None);
        assert_eq!(r.term, "renderer");
        assert_eq!(r.extension, None);
    }

    #[test]
    fn committed_scope_and_term() {
        let r = SearchRequest::build(Mode::Files, "in:Projects shader");
        assert_eq!(r.scope, Scope::In(home().join("Projects")));
        assert_eq!(r.term, "shader");
        assert_eq!(r.extension, None);
    }

    #[test]
    fn scope_with_extension_filter() {
        let r = SearchRequest::build(Mode::All, "in:~/Projects .rs renderer");
        assert_eq!(r.scope, Scope::In(home().join("Projects")));
        assert_eq!(r.extension.as_deref(), Some("rs"));
        assert_eq!(r.term, "renderer");
    }

    #[test]
    fn quoted_scope_with_spaces() {
        let r = SearchRequest::build(Mode::Files, "in:\"My Projects/test\" report");
        assert_eq!(r.scope, Scope::In(home().join("My Projects/test")));
        assert_eq!(r.term, "report");
    }

    #[test]
    fn nested_relative_scope() {
        let r = SearchRequest::build(Mode::Files, "in:Projects/hks-shell renderer");
        assert_eq!(r.scope, Scope::In(home().join("Projects/hks-shell")));
        assert_eq!(r.term, "renderer");
    }

    #[test]
    fn absolute_scope_kept() {
        let r = SearchRequest::build(Mode::Files, "in:/etc config");
        assert_eq!(r.scope, Scope::In(PathBuf::from("/etc")));
        assert_eq!(r.term, "config");
    }

    #[test]
    fn still_typing_scope_suggests() {
        // No trailing space → the path is still being typed.
        let r = SearchRequest::build(Mode::Files, "in:Pro");
        assert_eq!(r.scope, Scope::Suggest("Pro".to_string()));
        assert_eq!(r.term, "");
    }

    #[test]
    fn malformed_quote_still_typing() {
        // Unterminated quote must not panic; it's treated as still-typing.
        let r = SearchRequest::build(Mode::Files, "in:\"My Projects/test report");
        assert_eq!(
            r.scope,
            Scope::Suggest("My Projects/test report".to_string())
        );
    }

    #[test]
    fn empty_scope_token() {
        // `in:` alone → suggest with an empty partial (offer top directories).
        let r = SearchRequest::build(Mode::Files, "in:");
        assert_eq!(r.scope, Scope::Suggest(String::new()));
        assert_eq!(r.term, "");
    }

    #[test]
    fn empty_committed_scope_is_none() {
        // A space right after `in:` means no path was given → no scope.
        let r = SearchRequest::build(Mode::Files, "in: shader");
        assert_eq!(r.scope, Scope::None);
        assert_eq!(r.term, "shader");
    }

    #[test]
    fn scope_ignored_in_app_mode() {
        // App mode doesn't interpret `in:` — it's a literal term.
        let r = SearchRequest::build(Mode::Apps, "in:Projects");
        assert_eq!(r.scope, Scope::None);
        assert_eq!(r.term, "in:Projects");
    }

    #[test]
    fn dotdot_is_normalised() {
        let r = SearchRequest::build(Mode::Files, "in:Projects/../Documents notes");
        assert_eq!(r.scope, Scope::In(home().join("Documents")));
        assert_eq!(r.term, "notes");
    }
}
