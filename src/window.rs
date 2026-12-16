//! Standalone settings, notification and lab window lifecycles.
use content::{Content, Request};
use gpu::Gpu;
use host::Host;
use smithay_client_toolkit::shell::wlr_layer::{Anchor, LayerSurface};
use wayland_client::Connection;
use wayland_client::globals::registry_queue_init;
use wayland_client::protocol::{wl_keyboard, wl_output, wl_pointer, wl_surface};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::WpCursorShapeDeviceV1;
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_manager_v1::WpCursorShapeManagerV1;

#[cfg(feature = "lab")]
pub(crate) mod lab;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WindowRole {
    SettingsToplevel,
    Notification,
    #[cfg(feature = "lab")]
    Lab(lab::Mode),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WindowSpec {
    role: WindowRole,
    pub initial: [u32; 2],
    pub minimum: [u32; 2],
    pub resizable: bool,
}
impl WindowSpec {
    pub fn settings() -> Self {
        Self {
            role: WindowRole::SettingsToplevel,
            initial: crate::settings::INITIAL,
            minimum: crate::settings::MINIMUM,
            resizable: true,
        }
    }
    pub fn constrain(self, size: [u32; 2]) -> [u32; 2] {
        if self.resizable {
            [size[0].max(self.minimum[0]), size[1].max(self.minimum[1])]
        } else {
            self.initial
        }
    }
}

mod activation;
mod content;
mod gpu;
mod host;
mod input;
mod polling;
mod regions;
mod wayland;
struct Monitor {
    proxy: wl_output::WlOutput,
    size: Option<[u32; 2]>,
    rotated: bool,
}
struct Preview {
    size: [u32; 2],
    pending: [u32; 2],
    scale: f32,
    configured: bool,
    dirty: bool,
    closed: bool,
    blur_supported: bool,
    spec: WindowSpec,

    content: Content,
    layer: Option<LayerSurface>,
    surface: wl_surface::WlSurface,
    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    cursor_manager: Option<WpCursorShapeManagerV1>,
    cursor: Option<WpCursorShapeDeviceV1>,
    pointer_position: Option<[f64; 2]>,
    pointer_serial: u32,
    activation: activation::Activation,
    keymap: Option<xkbcommon::xkb::State>,
    monitors: std::collections::BTreeMap<u32, Monitor>,
    entered_outputs: Vec<u32>,
}
pub fn run_settings() {
    log::debug!("event=settings_open");
    run_window(Request::Settings);
}
fn notification_anchor(p: &str) -> Anchor {
    match p {
        "top-left" => Anchor::TOP | Anchor::LEFT,
        "bottom-left" => Anchor::BOTTOM | Anchor::LEFT,
        "bottom-right" => Anchor::BOTTOM | Anchor::RIGHT,
        _ => Anchor::TOP | Anchor::RIGHT,
    }
}
pub fn run_notifications() {
    if let Some(view) = crate::notifications::View::new() {
        run_window(Request::Notification(Box::new(view)));
    }
}

fn run_window(request: Request) {
    let conn = Connection::connect_to_env()
        .unwrap_or_else(|e| crate::diagnostics::wayland_failure("connect", e));
    let (globals, mut events) = registry_queue_init::<Preview>(&conn)
        .unwrap_or_else(|e| crate::diagnostics::wayland_failure("registry", e));
    let qh = events.handle();

    let (mut host, mut state) = Host::open(request, &globals, &qh);
    while !state.configured && !state.closed {
        events
            .blocking_dispatch(&mut state)
            .unwrap_or_else(|e| crate::diagnostics::wayland_failure("configure", e));
    }

    if !state.closed {
        run_frames(&conn, &mut events, &mut host, &mut state);
    }
    // run_frames owns the GPU surface. It must drop before the Wayland objects.
    host.close(&conn, &mut state);
}

fn run_frames(
    conn: &Connection,
    events: &mut wayland_client::EventQueue<Preview>,
    host: &mut Host,
    state: &mut Preview,
) {
    let qh = events.handle();
    let mut gpu = Gpu::new(conn, state);
    #[cfg(feature = "lab")]
    let intro = crate::animation::Track::new(
        0.0,
        1.0,
        std::time::Instant::now(),
        std::time::Duration::from_millis(220),
    );

    while !state.closed {
        state.activation.tick();
        state.poll_content();
        if state.closed {
            break;
        }
        let (opacity, settled) = state.opacity(
            #[cfg(feature = "lab")]
            &intro,
        );
        state.dirty |= !settled;
        if state.dirty {
            let frame_start = std::time::Instant::now();
            let context = gpu.configure(state);
            host.sync_geometry(state, &qh);
            if gpu.present(state, context, opacity, host.has_effect()) {
                if state.content.settings().is_some()
                    && std::env::var_os("HKS_SETTINGS_PROFILE").is_some()
                {
                    eprintln!(
                        "[settings-frame] CPU wall {:.3} ms",
                        frame_start.elapsed().as_secs_f64() * 1000.0
                    );
                }
                state.dirty = !settled;
            }
        }
        state.wait(conn, events);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_can_grow_but_never_shrink_below_minimum() {
        let spec = Request::Settings.spec();
        assert_eq!(spec.constrain([0, 0]), crate::settings::MINIMUM);
        assert_eq!(spec.constrain([1600, 900]), [1600, 900]);
    }

    #[test]
    fn banner_anchors_default_to_top_right() {
        for (position, anchor) in [
            ("top-left", Anchor::TOP | Anchor::LEFT),
            ("bottom-left", Anchor::BOTTOM | Anchor::LEFT),
            ("bottom-right", Anchor::BOTTOM | Anchor::RIGHT),
            ("top-right", Anchor::TOP | Anchor::RIGHT),
            ("unknown", Anchor::TOP | Anchor::RIGHT),
        ] {
            assert_eq!(notification_anchor(position), anchor);
        }
    }
}
