//! Bind the Wayland objects for a single toplevel or layer-shell overlay.
use super::activation::Activation;
use super::content::{Content, Request};
#[cfg(feature = "lab")]
use super::lab;
use super::{Preview, WindowRole, notification_anchor};
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shell::wlr_layer::{KeyboardInteractivity, Layer, LayerShell};
use wayland_client::Proxy;
use wayland_client::protocol::{wl_compositor, wl_seat};
use wayland_client::{Connection, QueueHandle};
use wayland_protocols::ext::background_effect::v1::client::ext_background_effect_manager_v1 as bg;
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_manager_v1::WpCursorShapeManagerV1;
use wayland_protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1, wp_fractional_scale_v1,
};
use wayland_protocols::wp::viewporter::client::{wp_viewport, wp_viewporter};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

pub(super) struct Host {
    pub(super) compositor: wl_compositor::WlCompositor,
    wm: Option<xdg_wm_base::XdgWmBase>,
    pub(super) viewport: wp_viewport::WpViewport,
    fractional: Option<wp_fractional_scale_v1::WpFractionalScaleV1>,
    pub(super) bg_manager: Option<bg::ExtBackgroundEffectManagerV1>,
    pub(super) xdg: Option<xdg_surface::XdgSurface>,
    top: Option<xdg_toplevel::XdgToplevel>,
    pub(super) regions: super::regions::Regions,
    _seat: Option<wl_seat::WlSeat>,
}
impl Host {
    pub(super) fn open(
        request: Request,
        globals: &wayland_client::globals::GlobalList,
        qh: &QueueHandle<Preview>,
    ) -> (Self, Preview) {
        let spec = request.spec();
        let banner = spec.role == WindowRole::Notification;
        let settings = spec.role == WindowRole::SettingsToplevel;
        #[cfg(feature = "lab")]
        let interactive = spec.role != WindowRole::Lab(lab::Mode::Preview);
        #[cfg(not(feature = "lab"))]
        let interactive = true;
        let compositor: wl_compositor::WlCompositor = globals
            .bind(qh, 1..=6, ())
            .unwrap_or_else(|e| crate::diagnostics::wayland_failure("wl_compositor", e));
        let wm: Option<xdg_wm_base::XdgWmBase> = if banner {
            None
        } else {
            Some(
                globals
                    .bind(qh, 1..=6, ())
                    .unwrap_or_else(|e| crate::diagnostics::wayland_failure("xdg_wm_base", e)),
            )
        };
        let layer_shell =
            if banner {
                Some(LayerShell::bind(globals, qh).unwrap_or_else(|e| {
                    crate::diagnostics::wayland_failure("zwlr_layer_shell_v1", e)
                }))
            } else {
                None
            };
        let viewporter: wp_viewporter::WpViewporter = globals
            .bind(qh, 1..=1, ())
            .unwrap_or_else(|e| crate::diagnostics::wayland_failure("wp_viewporter", e));
        let fs_manager: Option<wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1> =
            globals.bind(qh, 1..=1, ()).ok();
        let bg_manager: Option<bg::ExtBackgroundEffectManagerV1> = globals.bind(qh, 1..=1, ()).ok();
        let surface = compositor.create_surface(qh, ());
        let viewport = viewporter.get_viewport(&surface, qh, ());
        let fractional = fs_manager
            .as_ref()
            .map(|m| m.get_fractional_scale(&surface, qh, ()));
        if settings && fractional.is_none() {
            log::debug!("event=settings_scale_fallback reason=no_fractional_scale scale=1.0");
        }
        let xdg = wm.as_ref().map(|wm| wm.get_xdg_surface(&surface, qh, ()));
        let top = xdg.as_ref().map(|xdg| xdg.get_toplevel(qh, ()));
        if let Some(top) = top.as_ref() {
            let (title, app_id) = match spec.role {
                WindowRole::SettingsToplevel => ("hks-shell — Settings", "hks-shell-settings"),
                WindowRole::Notification => unreachable!("notifications use a layer surface"),
                #[cfg(feature = "lab")]
                WindowRole::Lab(mode) => mode.identity(),
            };
            top.set_title(title.into());
            top.set_app_id(app_id.into());
            top.set_min_size(spec.minimum[0] as i32, spec.minimum[1] as i32);
            // Fixed-size xdg-toplevels open floating by default in Niri.
            if !spec.resizable {
                top.set_max_size(spec.initial[0] as i32, spec.initial[1] as i32);
            }
        }
        let layer = layer_shell.as_ref().map(|shell| {
            let layer = shell.create_layer_surface(
                qh,
                surface.clone(),
                Layer::Overlay,
                Some("hks-shell-notifications"),
                None,
            );
            layer.set_anchor(notification_anchor(match &request {
                Request::Notification(n) => n.position(),
                _ => unreachable!("only notifications use a layer surface"),
            }));
            layer.set_margin(0, 0, 0, 0);
            layer.set_exclusive_zone(0);
            layer.set_keyboard_interactivity(KeyboardInteractivity::None);
            layer.set_size(spec.initial[0], spec.initial[1]);
            layer
        });
        let cursor_manager: Option<WpCursorShapeManagerV1> = if interactive {
            globals.bind(qh, 1..=1, ()).ok()
        } else {
            None
        };
        let _seat: Option<wl_seat::WlSeat> = if interactive {
            globals.bind(qh, 1..=8, ()).ok()
        } else {
            None
        };

        let activation = Activation::new(
            if banner {
                globals.bind(qh, 1..=1, ()).ok()
            } else {
                None
            },
            _seat.clone(),
        );
        let content = match request {
            Request::Settings => Content::Settings(Box::new({
                if std::env::args().any(|a| a == "--notification-center") {
                    crate::settings::Settings::notification_center()
                } else {
                    crate::settings::Settings::default()
                }
            })),
            Request::Notification(n) => Content::Notification(n),
            #[cfg(feature = "lab")]
            Request::Lab(mode) => {
                Content::Lab(Box::new(lab::State::new(mode, _seat.clone(), top.clone())))
            }
        };
        let mut state = Preview {
            size: spec.initial,
            pending: spec.initial,
            scale: 1.0,
            configured: false,
            dirty: false,
            closed: false,
            blur_supported: false,
            spec,

            content,
            layer,
            surface: surface.clone(),
            pointer: None,
            keyboard: None,
            cursor_manager,
            cursor: None,
            pointer_position: None,
            pointer_serial: 0,
            activation,
            keymap: None,
            monitors: Default::default(),
            entered_outputs: Vec::new(),
        };
        for g in globals.contents().clone_list() {
            if g.interface == "wl_output" {
                state.bind_monitor(globals.registry(), g.name, g.version, qh);
            }
        }
        if let Some(layer) = state.layer.as_ref() {
            layer.commit();
        } else {
            surface.commit();
        }

        (
            Self {
                compositor,
                wm,
                viewport,
                fractional,
                bg_manager,
                xdg,
                top,
                regions: Default::default(),
                _seat,
            },
            state,
        )
    }
    pub(super) fn close(self, conn: &Connection, state: &mut Preview) {
        state.activation.cancel();
        self.regions.destroy();
        if let Some(f) = self.fractional {
            f.destroy();
        }
        if let Some(cursor) = state.cursor.take() {
            cursor.destroy();
        }
        if let Some(pointer) = state.pointer.take()
            && pointer.version() >= 3
        {
            pointer.release();
        }
        if let Some(keyboard) = state.keyboard.take()
            && keyboard.version() >= 3
        {
            keyboard.release();
        }
        self.viewport.destroy();
        if let Some(top) = self.top {
            top.destroy();
        }
        if let Some(xdg) = self.xdg {
            xdg.destroy();
        }
        if let Some(layer) = state.layer.take() {
            drop(layer);
        } else {
            state.surface.destroy();
        }
        if let Some(wm) = self.wm {
            wm.destroy();
        }
        let _ = conn.flush();
        if let Some(settings) = state.content.settings_mut() {
            settings.finish_glass();
        }
    }
}
