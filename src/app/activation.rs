//! Keep delayed results tied to the activation that submitted them. A catalogue
//! refresh can reorder rows while systemd is arranging the scope.
use super::App;
use crate::search::{SearchRequest, SearchResult};

struct Request {
    handoff: crate::launch::Pending,
    result: SearchResult,
    term: String,
    dismissed: bool,
}

#[derive(Default)]
pub(super) struct Activation {
    request: Option<Request>,
    failure: Option<(String, &'static str)>,
}

impl Activation {
    pub(super) fn dismiss(&mut self) {
        self.failure = None;
        if let Some(request) = &mut self.request {
            request.dismissed = true;
        }
    }

    pub(super) fn pending(&self) -> bool {
        self.request.is_some()
    }

    pub(super) fn message(&self, result: &SearchResult) -> Option<&'static str> {
        let (id, message) = self.failure.as_ref()?;
        (result.id.as_ref() == Some(id)).then_some(*message)
    }
}

impl App {
    pub(super) fn activate_result(&mut self, result: SearchResult) {
        if self.activation.pending() {
            return;
        }
        if self.activation.failure.take().is_some() {
            self.refresh();
        }
        match result.action.run() {
            Err(message) => self.show_launch_error(&result, message),
            Ok(Some(handoff)) => {
                self.activation.request = Some(Request {
                    handoff,
                    result,
                    dismissed: false,
                    term: SearchRequest::build(self.launcher.mode, &self.launcher.query).term,
                });
            }
            Ok(None) => self.hide(),
        }
    }

    fn show_launch_error(&mut self, result: &SearchResult, message: &'static str) {
        log::warn!("event=activation_failed reason={message:?}");
        self.activation.failure = result.id.clone().map(|id| (id, message));
        self.refresh();
    }

    pub(super) fn poll_activation(&mut self) {
        let Some(status) = self
            .activation
            .request
            .as_mut()
            .and_then(|r| r.handoff.poll())
        else {
            return;
        };
        let request = self.activation.request.take().expect("pending activation");
        let current =
            !request.dismissed && self.ui.is_some() && self.transition.close_anim.is_none();
        if let Err(message) = status {
            if current {
                self.show_launch_error(&request.result, message);
            } else {
                log::warn!("event=activation_failed reason={message:?}");
            }
            return;
        }
        crate::search::record(&request.result);
        if request.result.source.persists_usage()
            && let Some(id) = &request.result.id
        {
            self.search.record_usage(id, &request.term);
        }
        if current {
            self.hide();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failure_follows_the_entry_across_refresh_and_clears_on_edit() {
        let mut activation = Activation {
            failure: Some(("app:test".into(), "missing")),
            ..Default::default()
        };
        let mut row = SearchResult::info("Same title", None);
        row.id = Some("app:other".into());
        assert_eq!(activation.message(&row), None);
        row.id = Some("app:test".into());
        assert_eq!(activation.message(&row), Some("missing"));
        activation.dismiss();
        assert_eq!(activation.message(&row), None);
    }
}
