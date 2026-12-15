//! Wayland callbacks for outputs, surface configuration and frame feedback.

use super::{App, on_screen};
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::seat::SeatState;
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shell::wlr_layer::{
    LayerShellHandler, LayerSurface, LayerSurfaceConfigure,
};
use smithay_client_toolkit::{
    delegate_keyboard, delegate_layer, delegate_output, delegate_pointer, delegate_registry,
    delegate_seat, registry_handlers,
};
use std::time::Instant;
use wayland_client::protocol::{wl_compositor, wl_output, wl_region, wl_surface};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum};
use wayland_protocols::ext::background_effect::v1::client::ext_background_effect_manager_v1;
use wayland_protocols::ext::background_effect::v1::client::ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1;
use wayland_protocols::ext::background_effect::v1::client::ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1;
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::WpCursorShapeDeviceV1;
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_manager_v1::WpCursorShapeManagerV1;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_v1;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_v1::WpFractionalScaleV1;
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;
use wayland_protocols::wp::viewporter::client::wp_viewporter::WpViewporter;

/// The single place a raw `wp_fractional_scale_v1` value (the protocol reports
/// `scale = numerator / 120`) is converted into a render scale factor.
fn render_scale_from_preferred(numerator: u32) -> f32 {
    numerator as f32 / 120.0
}

impl Dispatch<wl_compositor::WlCompositor, ()> for App {
    fn event(
        _state: &mut Self,
        _compositor: &wl_compositor::WlCompositor,
        _event: wl_compositor::Event,
        _data: &(),
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_surface::WlSurface, ()> for App {
    fn event(
        _state: &mut Self,
        _surface: &wl_surface::WlSurface,
        _event: wl_surface::Event,
        _data: &(),
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wayland_client::protocol::wl_callback::WlCallback, ()> for App {
    fn event(
        state: &mut Self,
        proxy: &wayland_client::protocol::wl_callback::WlCallback,
        event: wayland_client::protocol::wl_callback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wayland_client::protocol::wl_callback::Event::Done { .. } = event {
            let animating = state.close_anim.is_some()
                || state.scrolling()
                || state.mode_animating()
                || state.sel_grow_animating()
                || state.panel_animating()
                || state.reveal_animating()
                || state.ui_intro_animating()
                || state.geometry_animating()
                || state.scope_icon_animating();
            if let Some(ui) = state.ui.as_mut()
                && ui.frame_callback.as_ref() == Some(proxy)
            {
                crate::perf::frame_interval(
                    crate::perf::Stage::CallbackInterval,
                    &mut ui.last_anim_callback,
                    Instant::now(),
                    animating,
                );
                ui.frame_callback = None;
                ui.frame_gate.release();
            }
        }
    }
}

impl LayerShellHandler for App {
    fn closed(
        &mut self,
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
        layer: &LayerSurface,
    ) {
        // An event from a previously destroyed layer must not close its successor.
        if !self
            .ui
            .as_ref()
            .is_some_and(|ui| ui.layer_surface.wl_surface() == layer.wl_surface())
        {
            return;
        }
        self.hide_now();
    }

    fn configure(
        &mut self,
        connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
        layer: &LayerSurface,
        _configure: LayerSurfaceConfigure,
        _serial: u32,
    ) {
        // Configure is asynchronous; never attach to an old surface's event.
        if !self
            .ui
            .as_ref()
            .is_some_and(|ui| ui.layer_surface.wl_surface() == layer.wl_surface())
        {
            return;
        }
        let _configure = crate::perf::span(crate::perf::Stage::Configure);
        // Diagnostic (2.2.1): log the ordering of the first configure vs the
        // first preferred_scale, so we know whether the scale is known by the
        // time the renderer is created — without relying on it as an invariant.
        if !self.first_configure_seen {
            self.first_configure_seen = true;
            eprintln!(
                "[2.2.1] first configure; preferred_scale so far = {:?}",
                self.preferred_scale
            );
        }
        self.ensure_renderer(connection);
        if self.ui.is_none() {
            return;
        }
        // Fold in the intro stretch so the destination matches the committed
        // surface size (buffer stays design-size → uniform scale).
        let (dw, dh) = self.intro_offset();
        if let Some(ui) = self.ui.as_mut() {
            let (w, h) = (ui.surface_width, ui.surface_height); // design
            if let Some(renderer) = ui.renderer.as_mut() {
                renderer.resize(w as u32, h as u32);
                if ui.canvas_height.is_some() {
                    renderer.set_visual_height(self.panel_h);
                }
            }
            // Viewport maps the design-space buffer down to the on-screen size.
            ui.destination = if let Some(capacity) = ui.canvas_height {
                (
                    (on_screen(w) + 2 * ui.padding).max(1),
                    (on_screen(capacity) + 2 * ui.padding).max(1),
                )
            } else {
                (
                    (on_screen(w) + dw + 2 * ui.padding).max(1),
                    (on_screen(h) + dh + 2 * ui.padding).max(1),
                )
            };
            ui.viewport
                .set_destination(ui.destination.0, ui.destination.1);
        }
        self.refresh(); // sets the dirty flag; one coalesced present per loop
    }
}

impl Dispatch<WpViewporter, ()> for App {
    fn event(
        _state: &mut Self,
        _proxy: &WpViewporter,
        _event: <WpViewporter as Proxy>::Event,
        _data: &(),
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WpViewport, ()> for App {
    fn event(
        _state: &mut Self,
        _proxy: &WpViewport,
        _event: <WpViewport as Proxy>::Event,
        _data: &(),
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
    ) {
    }
}

// The background-effect capability is advertised on bind and may change.
impl Dispatch<ExtBackgroundEffectManagerV1, ()> for App {
    fn event(
        state: &mut Self,
        _: &ExtBackgroundEffectManagerV1,
        event: ext_background_effect_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_background_effect_manager_v1::Event::Capabilities { flags } = event {
            state.blur_supported = matches!(flags, WEnum::Value(value) if value.contains(ext_background_effect_manager_v1::Capability::Blur));
        }
    }
}
impl Dispatch<ExtBackgroundEffectSurfaceV1, ()> for App {
    fn event(
        _: &mut Self,
        _: &ExtBackgroundEffectSurfaceV1,
        _: <ExtBackgroundEffectSurfaceV1 as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
impl Dispatch<wl_region::WlRegion, ()> for App {
    fn event(
        _: &mut Self,
        _: &wl_region::WlRegion,
        _: wl_region::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

// The fractional-scale manager carries no events.
impl Dispatch<WpFractionalScaleManagerV1, ()> for App {
    fn event(
        _state: &mut Self,
        _proxy: &WpFractionalScaleManagerV1,
        _event: <WpFractionalScaleManagerV1 as Proxy>::Event,
        _data: &(),
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WpFractionalScaleV1, ()> for App {
    fn event(
        state: &mut Self,
        proxy: &WpFractionalScaleV1,
        event: <WpFractionalScaleV1 as Proxy>::Event,
        _data: &(),
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            if scale == 0
                || !state
                    .ui
                    .as_ref()
                    .and_then(|u| u.fractional_scale.as_ref())
                    .is_some_and(|active| active == proxy)
            {
                return;
            }
            let render_scale = render_scale_from_preferred(scale);
            state.preferred_scale = Some(render_scale);
            state.dirty = true;
            // Diagnostic (2.2.1): raw numerator, computed f32, and whether this
            // arrived before or after the first configure of the current show.
            eprintln!(
                "[2.2.1] preferred_scale raw={scale} -> render_scale={render_scale:.4} \
                 (before_first_configure={})",
                !state.first_configure_seen
            );
        }
    }
}

// Cursor-shape protocol objects carry no events.
impl Dispatch<WpCursorShapeManagerV1, ()> for App {
    fn event(
        _state: &mut Self,
        _proxy: &WpCursorShapeManagerV1,
        _event: <WpCursorShapeManagerV1 as Proxy>::Event,
        _data: &(),
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WpCursorShapeDeviceV1, ()> for App {
    fn event(
        _state: &mut Self,
        _proxy: &WpCursorShapeDeviceV1,
        _event: <WpCursorShapeDeviceV1 as Proxy>::Event,
        _data: &(),
        _connection: &Connection,
        _queue_handle: &QueueHandle<Self>,
    ) {
    }
}

impl App {
    /// Adopt the compositor-reported logical size of `output`. It comes from
    /// xdg-output, so it's already in layer-shell logical coordinates (fractional
    /// -scale aware, unlike a wl_output mode / integer scale). With a single
    /// output this is the screen the panel is anchored against.
    fn learn_output_size(&mut self, output: &wl_output::WlOutput) {
        if let Some((w, h)) = self.output_state.info(output).and_then(|i| i.logical_size)
            && w > 0
            && h > 0
            && (w, h) != (self.output_width, self.output_height)
        {
            self.output_width = w;
            self.output_height = h;
            eprintln!("[2.1] output logical size = {w}x{h}");
        }
    }
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }

    fn new_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        self.learn_output_size(&output);
    }

    fn update_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        self.learn_output_size(&output);
    }

    fn output_destroyed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wl_output::WlOutput,
    ) {
    }
}

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }

    registry_handlers![SeatState, OutputState];
}

delegate_registry!(App);
delegate_seat!(App);
delegate_pointer!(App);
delegate_keyboard!(App);
delegate_layer!(App);
delegate_output!(App);
