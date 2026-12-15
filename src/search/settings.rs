//! Built-in settings entry; available even from an uninstalled preview build.
use super::{
    Action, Mode, ProviderId, ResultSource, Scope, SearchProvider, SearchRequest, SearchResult,
};

const TITLE: &str = "Settings";
const ICON: &str = "filetype:settings-app";
const ALIASES: [&str; 4] = ["hks-shell settings", "settings", "preferences", "настройки"];

pub(super) struct SettingsProvider {
    program: Option<String>,
}
impl SettingsProvider {
    pub fn new() -> Self {
        Self {
            program: std::env::current_exe()
                .ok()
                .and_then(|path| path.into_os_string().into_string().ok()),
        }
    }
    fn row(&self, score: i64) -> Option<SearchResult> {
        Some(SearchResult {
            id: Some("builtin:hks-shell-settings".into()),
            source: ResultSource::Settings,
            title: TITLE.into(),
            subtitle: Some("Configure launcher and appearance".into()),
            icon: Some(ICON.into()),
            score,
            action: Action::Launch {
                program: self.program.clone()?,
                terminal: false,
                working_dir: None,
                args: vec!["--settings".into()],
            },
        })
    }
}
impl SearchProvider for SettingsProvider {
    fn id(&self) -> ProviderId {
        ProviderId::Settings
    }
    fn supports(&self, mode: Mode) -> bool {
        matches!(mode, Mode::All | Mode::Apps)
    }
    fn search(&self, request: &SearchRequest) -> Vec<SearchResult> {
        if !self.supports(request.mode)
            || !matches!(request.scope, Scope::None)
            || request.extension.is_some()
        {
            return Vec::new();
        }
        let term = request.term.trim().to_lowercase();
        if term.is_empty() {
            return Vec::new();
        }
        // Pin explicit settings requests. Partial queries match prefixes or
        // words without making this entry appear for unrelated fuzzy queries.
        let score = if ALIASES.contains(&term.as_str()) {
            i64::MAX
        } else if term.chars().count() >= 2 && ALIASES.iter().any(|alias| alias.starts_with(&term))
        {
            100
        } else {
            return Vec::new();
        };
        self.row(score).into_iter().collect()
    }
    fn all(&self) -> Vec<SearchResult> {
        self.row(0).into_iter().collect()
    }
    fn icon_names(&self) -> Vec<String> {
        vec![ICON.into()]
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_launch_current_executable() {
        let provider = SettingsProvider {
            program: Some("/preview/hks-shell".into()),
        };
        for mode in [Mode::All, Mode::Apps] {
            for query in [
                "settings",
                "HKS-SHELL SETTINGS",
                "preferences",
                "настройки",
                "sett",
            ] {
                let results = provider.search(&SearchRequest::build(mode, query));
                assert_eq!(results.len(), 1);
                assert_eq!(results[0].source, ResultSource::Settings);
                assert_eq!(results[0].title, "Settings");
                assert!(results[0].uses_own_icon_tile());
                let mut external = results[0].clone();
                external.id = Some("app:external.desktop".into());
                assert!(!external.uses_own_icon_tile());
                assert_eq!(results[0].icon.as_deref(), Some("filetype:settings-app"));
                assert!(
                    matches!(&results[0].action,Action::Launch {program, args, terminal: false, ..} if program=="/preview/hks-shell" && args.len()==1 && args[0]=="--settings")
                );
            }
        }
        for mode in [Mode::Files, Mode::Clipboard] {
            assert!(
                provider
                    .search(&SearchRequest::build(mode, "settings"))
                    .is_empty()
            );
        }
        for query in ["", ".rs settings", "in:Projects settings", "firefox"] {
            assert!(
                provider
                    .search(&SearchRequest::build(Mode::All, query))
                    .is_empty()
            );
        }
        assert_eq!(provider.all().len(), 1);
        assert!(SettingsProvider { program: None }.all().is_empty());
    }
}
