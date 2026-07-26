//! Calculator: the `/c <expr>` forced mode and the automatic detector that
//! evaluates an obvious math expression typed without `/c`. Enter copies the
//! result. Float semantics, so `5/2 = 2.5`.

use super::{Action, ResultSource, SearchResult};

/// If `input` is *unambiguously* a math expression, return the trimmed
/// expression; otherwise `None`. Deliberately strict so dates, paths, versions
/// and IPs are never auto-evaluated (the auto path must not hijack a real query).
///
/// A candidate must: contain a digit and a real operator, use only math
/// characters, not be a bare number, and not be a slash-command. Dotted/dashed
/// number groups (`2026-07-25`, `1.2.3`, `127.0.0.1`) are rejected as non-math.
pub fn detect_math_expression(input: &str) -> Option<&str> {
    // Tolerate a trailing "=" (people type "2+2=" out of habit): evaluate what
    // comes before it, so the answer card stays up instead of vanishing.
    let s = input.trim();
    let s = s.strip_suffix('=').unwrap_or(s).trim();
    if s.is_empty() || s.starts_with('/') {
        return None;
    }
    // Only math characters (this alone rejects paths, versions with letters,
    // "hello", "file-123", "niri-26.04", …).
    if !s
        .chars()
        .all(|c| c.is_ascii_digit() || " +-*/^%().".contains(c))
    {
        return None;
    }
    if !s.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    // Reject date / version / IP shapes: only digits and `.`/`-` separators with
    // two or more separators (e.g. 2026-07-25, 1.2.3, 127.0.0.1). A genuine
    // subtraction like "10-5" (one separator) is still allowed.
    if s.chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | ' '))
    {
        let seps = s.chars().filter(|&c| c == '.' || c == '-').count();
        if seps >= 2 {
            return None;
        }
    }
    // Require a real operator, so a bare or parenthesised number isn't "math".
    if !s.chars().any(|c| "+-*/^%".contains(c)) {
        return None;
    }
    Some(s)
}

/// Evaluate `expr`, auto-closing any unclosed parens (Spotlight-style, so
/// `8*(5+4` → `8*(5+4)`). `None` on a parse error or non-finite result.
fn eval(expr: &str) -> Option<f64> {
    let opens = expr.matches('(').count();
    let closes = expr.matches(')').count();
    let mut e = expr.to_string();
    if opens > closes {
        e.push_str(&")".repeat(opens - closes));
    }
    match fasteval::ez_eval(&e, &mut fasteval::EmptyNamespace) {
        Ok(value) if value.is_finite() => Some(value),
        _ => None,
    }
}

/// The automatic calculator: a single answer row when `input` is
/// clearly math and evaluates, else `None`. Never an error row — on anything
/// doubtful the normal search just continues.
pub fn auto(input: &str) -> Option<SearchResult> {
    let expr = detect_math_expression(input)?;
    let value = eval(expr)?;
    Some(answer_row(expr, value))
}

/// A calculator answer row: big number as the title (the renderer shows it
/// large), the expression as the subtitle; Enter copies just the number.
fn answer_row(expr: &str, value: f64) -> SearchResult {
    let text = format_number(value);
    SearchResult {
        id: None,
        source: ResultSource::Calculator,
        title: text.clone(),
        subtitle: Some(format!("{} =", expr.trim())),
        icon: None,      // the calc field has its own plate, no row icon
        score: i64::MAX, // always first
        action: Action::Copy { text },
    }
}

/// Format a result: integers without a decimal point, otherwise trimmed.
fn format_number(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        return format!("{}", value as i64);
    }
    let s = format!("{value:.10}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

#[cfg(test)]
mod tests {
    use super::detect_math_expression as det;

    #[test]
    fn accepts_math() {
        for s in [
            "2+2", "12 * 3", "(5+3)/2", "2^10", "8*(5+4", "100%7", "10-5", "2+2=", "12*8+5 =",
        ] {
            assert!(det(s).is_some(), "should accept {s:?}");
        }
    }

    #[test]
    fn rejects_non_math() {
        for s in [
            "2026-07-25",
            "1.2.3",
            "127.0.0.1",
            "/home/hks",
            "foo/bar",
            "niri-26.04",
            "file-123",
            "hello",
            "42",
            "3.14",
            "",
            "/c 2+2",
        ] {
            assert!(det(s).is_none(), "should reject {s:?}");
        }
    }

    #[test]
    fn evaluates_with_autoclose() {
        assert_eq!(super::eval("8*(5+4"), Some(72.0));
        assert_eq!(super::eval("2+2"), Some(4.0));
        assert_eq!(super::eval("5/2"), Some(2.5));
        assert!(super::eval("2//").is_none());
    }
}
