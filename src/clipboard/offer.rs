//! Policy for passive clipboard history. No data pipe is requested until
//! the selection event has identified this exact offer as regular text.

use super::history::MAX_BYTES;
use super::transfer::Transfer;
use std::io;
use std::os::fd::{AsFd, BorrowedFd};

// Store the policy on the actual Wayland offer. Even if several offers arrive
// together, their MIME types and confidentiality markers never get combined.
#[derive(Default)]
pub(super) struct Formats {
    sensitive: bool,
    text: Option<(u8, String)>,
}

impl Formats {
    pub fn add(&mut self, mime: String) {
        let (kind, params) = mime.split_once(';').unwrap_or((&mime, ""));
        let kind = kind.trim();
        if kind.eq_ignore_ascii_case("x-kde-passwordManagerHint")
            || kind.eq_ignore_ascii_case("application/x-kde-passwordManagerHint")
        {
            self.sensitive = true;
            self.text = None;
            return;
        }
        if self.sensitive {
            return;
        }
        // Only plain text goes into passive history. Keep the original MIME
        // spelling for receive, including parameters and XWayland aliases.
        let priority = if kind.eq_ignore_ascii_case("text/plain") {
            if params.trim().eq_ignore_ascii_case("charset=utf-8") {
                3
            } else {
                1
            }
        } else if kind.eq_ignore_ascii_case("UTF8_STRING") {
            2
        } else if kind.eq_ignore_ascii_case("TEXT") || kind.eq_ignore_ascii_case("STRING") {
            0
        } else {
            return;
        };
        if self.text.as_ref().is_none_or(|(best, _)| priority > *best) {
            self.text = Some((priority, mime));
        }
    }

    pub fn receive(&mut self, request: impl FnOnce(String, BorrowedFd<'_>)) -> Option<Transfer> {
        let (_, mime) = self.text.take()?;
        let (reader, writer) = io::pipe().ok()?;
        let transfer = Transfer::new(reader, MAX_BYTES).ok()?;
        request(mime, writer.as_fd());
        Some(transfer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use std::io::Write;

    fn formats(types: &[&str]) -> Formats {
        let mut result = Formats::default();
        for mime in types {
            result.add(mime.to_string());
        }
        result
    }

    #[test]
    fn confidential_markers_veto_the_whole_offer_in_any_order() {
        for marker in [
            "x-kde-passwordManagerHint",
            "application/x-kde-passwordmanagerhint",
            " X-KDE-PasswordManagerHint ; version=1",
        ] {
            for pair in [[marker, "text/plain"], ["UTF8_STRING", marker]] {
                let mut offer = formats(&pair);
                assert!(
                    offer
                        .receive(|_, _| panic!("private data requested"))
                        .is_none()
                );
            }
        }
    }

    #[test]
    fn mixed_offers_use_the_exact_preferred_text_format_once() {
        let mut protected = formats(&["text/plain", "x-kde-passwordManagerHint"]);
        let utf8 = "Text/Plain; Charset=UTF-8";
        let mut public = formats(&["text/html", "STRING", "UTF8_STRING", utf8, "text/plain"]);
        let mut binary = formats(&["image/png", "text/html", "text/uri-list"]);
        assert!(protected.receive(|_, _| panic!()).is_none());
        assert!(binary.receive(|_, _| panic!()).is_none());
        let transfer = public
            .receive(|mime, fd| {
                assert_eq!(mime, utf8);
                File::from(fd.try_clone_to_owned().unwrap())
                    .write_all("данные".as_bytes())
                    .unwrap();
            })
            .unwrap();
        assert_eq!(transfer.wait().unwrap(), "данные".as_bytes());
        assert!(public.receive(|_, _| panic!()).is_none());
    }
}
