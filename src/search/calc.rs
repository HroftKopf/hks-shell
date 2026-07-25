//! Calculator command: `/c <expression>` evaluates a math expression right in
//! the launcher (float semantics, so `5/2 = 2.5`). Enter copies the result.

use super::{Action, ResultSource, SearchResult};

/// Evaluate `expr` and return a single result row (or a hint/error row).
pub fn evaluate(expr: &str) -> Vec<SearchResult> {
    if expr.is_empty() {
        return vec![row(
            "Type a math expression, e.g. 12 * 3 + 4",
            None,
            Action::None,
        )];
    }
    match fasteval::ez_eval(expr, &mut fasteval::EmptyNamespace) {
        Ok(value) if value.is_finite() => {
            let text = format_number(value);
            // Displayed as " = N"; Enter copies just the number.
            vec![row(
                &format!(" = {text}"),
                Some(expr),
                Action::Copy { text },
            )]
        }
        _ => vec![row("= ?", Some(expr), Action::None)],
    }
}

fn row(title: &str, subtitle: Option<&str>, action: Action) -> SearchResult {
    SearchResult {
        // Calculator results are ephemeral — never persisted to usage history.
        id: None,
        source: ResultSource::Calculator,
        title: title.to_string(),
        subtitle: subtitle.map(str::to_string),
        icon: Some("filetype:calc".to_string()),
        score: 0,
        action,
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
