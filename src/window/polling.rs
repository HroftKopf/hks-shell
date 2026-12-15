//! Wait for events without blocking animation or background work.
use super::Preview;
#[cfg(feature = "lab")]
use super::WindowRole;
use super::content::Content;
#[cfg(feature = "lab")]
use super::lab;
use wayland_client::Connection;

impl Preview {
    fn needs_poll(&self) -> bool {
        let banner = matches!(self.content, Content::Notification(_));
        let settings_active = self.content.settings().is_some_and(|s| {
            s.opening_config()
                || s.sound_active()
                || s.wallpaper_pending()
                || s.scroll_animating()
                || s.toggles_animating()
                || s.notification_active()
                || s.displays_active()
                || s.system_theme_pending()
                || s.glass_pending()
                || s.theme_animating()
        });
        let poll_window = self.dirty || settings_active || banner;
        #[cfg(feature = "lab")]
        let poll_window = poll_window || self.spec.role == WindowRole::Lab(lab::Mode::Scene);

        poll_window
    }
    fn timeout_ns(&self) -> i64 {
        let banner = matches!(self.content, Content::Notification(_));
        let idle_poll_ns = 100_000_000;
        #[cfg(feature = "lab")]
        let idle_poll_ns = if self.spec.role == WindowRole::Lab(lab::Mode::Scene) {
            16_000_000
        } else {
            idle_poll_ns
        };
        if self.dirty {
            if banner { 2_000_000 } else { 0 }
        } else if self.content.settings().is_some_and(|s| {
            s.sound_animating()
                || s.scroll_animating()
                || s.toggles_animating()
                || s.notification_animating()
                || s.displays_animating()
                || s.theme_animating()
        }) {
            5_000_000
        } else if self
            .content
            .settings()
            .is_some_and(|s| s.sound_pending() || s.wallpaper_pending())
        {
            16_000_000
        } else if banner {
            40_000_000
        } else if self
            .content
            .settings()
            .is_some_and(|s| s.notification_active() || s.displays_active())
        {
            250_000_000
        } else {
            idle_poll_ns
        }
    }
    pub(super) fn wait(
        &mut self,
        conn: &Connection,
        events: &mut wayland_client::EventQueue<Self>,
    ) {
        if self.needs_poll() {
            events
                .dispatch_pending(self)
                .unwrap_or_else(|e| crate::diagnostics::wayland_failure("dispatch", e));
            let _ = conn.flush();
            // Read close/resize events even while continuously animating.
            if let Some(guard) = events.prepare_read() {
                use rustix::event::{PollFd, PollFlags, Timespec, poll};
                use std::os::fd::AsFd;
                let fd = conn.as_fd();
                let mut fds = [PollFd::new(&fd, PollFlags::IN)];
                let timeout = Timespec {
                    tv_sec: 0,
                    tv_nsec: self.timeout_ns(),
                };
                if poll(&mut fds, Some(&timeout)).is_ok()
                    && fds[0].revents().contains(PollFlags::IN)
                {
                    let _ = guard.read();
                }
            }
        } else {
            events
                .blocking_dispatch(self)
                .unwrap_or_else(|e| crate::diagnostics::wayland_failure("dispatch", e));
        }
    }
}
