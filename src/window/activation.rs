//! Request an activation token for the exact notification pointer press.
use super::Preview;
use std::time::{Duration, Instant};
use wayland_client::protocol::{wl_seat, wl_surface};
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::xdg::activation::v1::client::{
    xdg_activation_token_v1 as token, xdg_activation_v1 as activation,
};

struct Pending {
    proxy: token::XdgActivationTokenV1,
    target: (u32, i32),
    deadline: Instant,
}

pub(super) struct Activation {
    manager: Option<activation::XdgActivationV1>,
    seat: Option<wl_seat::WlSeat>,
    pending: Option<Pending>,
}

impl Activation {
    pub fn new(
        manager: Option<activation::XdgActivationV1>,
        seat: Option<wl_seat::WlSeat>,
    ) -> Self {
        Self {
            manager,
            seat,
            pending: None,
        }
    }

    pub fn click(
        &mut self,
        target: (u32, i32),
        serial: u32,
        surface: &wl_surface::WlSurface,
        qh: &QueueHandle<Preview>,
    ) {
        if target.1 == -2 {
            if self
                .pending
                .as_ref()
                .is_some_and(|p| p.target.0 == target.0)
            {
                self.cancel();
            }
            crate::notifications::send_click(target, None);
            return;
        }
        // One in-flight click prevents repeated presses from sending duplicate
        // actions while the compositor responds.
        if self.pending.is_some() {
            return;
        }
        let (Some(manager), Some(seat)) = (&self.manager, &self.seat) else {
            crate::notifications::send_click(target, None);
            return;
        };
        let proxy = manager.get_activation_token(qh, ());
        proxy.set_serial(serial, seat);
        proxy.set_surface(surface);
        proxy.commit();
        self.pending = Some(Pending {
            proxy,
            target,
            deadline: Instant::now() + Duration::from_millis(250),
        });
    }

    fn finish(&mut self, token: Option<&str>) {
        if let Some(pending) = self.pending.take() {
            pending.proxy.destroy();
            crate::notifications::send_click(pending.target, token);
        }
    }

    pub fn tick(&mut self) {
        if self
            .pending
            .as_ref()
            .is_some_and(|p| Instant::now() >= p.deadline)
        {
            // Unsupported or slow compositor: preserve the old action behavior.
            self.finish(None);
        }
    }

    pub fn cancel(&mut self) {
        if let Some(pending) = self.pending.take() {
            pending.proxy.destroy();
        }
    }
}

delegate_noop!(Preview: ignore activation::XdgActivationV1);

impl Dispatch<token::XdgActivationTokenV1, ()> for Preview {
    fn event(
        state: &mut Self,
        proxy: &token::XdgActivationTokenV1,
        event: token::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let token::Event::Done { token } = event
            && state
                .activation
                .pending
                .as_ref()
                .is_some_and(|p| &p.proxy == proxy)
        {
            state.activation.finish(Some(&token));
        }
    }
}
