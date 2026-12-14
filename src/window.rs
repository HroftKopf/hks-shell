//! Window layout contracts and the standalone xdg-toplevel host.
#![allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowRole {
    LauncherOverlay,
    SettingsToplevel,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowSpec {
    pub role: WindowRole,
    pub initial: [u32; 2],
    pub minimum: [u32; 2],
    pub resizable: bool,
}
impl WindowSpec {
    pub fn settings() -> Self {
        Self {
            role: WindowRole::SettingsToplevel,
            initial: [900, 600],
            minimum: [520, 320],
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

// Standalone xdg-shell preview. Owns its connection and GPU surface; never
// participates in launcher IPC and never changes launcher state.
use crate::renderer::{
    groups::GroupRenderer,
    hierarchy::{Label, LayerNode, Rect, SceneIcon, Transform},
    layout::{horizontal_split, vertical_rows},
    panels::Panel,
    scale::RenderContext,
};
use raw_window_handle::{
    RawDisplayHandle, RawWindowHandle, WaylandDisplayHandle, WaylandWindowHandle,
};
use smithay_client_toolkit::{
    delegate_layer,
    shell::{
        WaylandSurface,
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
    },
};
use std::ffi::c_void;
use std::ptr::NonNull;
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_compositor, wl_keyboard, wl_output, wl_pointer, wl_registry, wl_seat, wl_surface,
    },
};
use wayland_protocols::wp::{
    fractional_scale::v1::client::{wp_fractional_scale_manager_v1, wp_fractional_scale_v1},
    viewporter::client::{wp_viewport, wp_viewporter},
};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

use wayland_client::{WEnum, protocol::wl_region};
use wayland_protocols::ext::background_effect::v1::client::{
    ext_background_effect_manager_v1 as bg, ext_background_effect_surface_v1 as bg_surface,
};
use wayland_protocols::wp::cursor_shape::v1::client::{
    wp_cursor_shape_device_v1::{Shape, WpCursorShapeDeviceV1},
    wp_cursor_shape_manager_v1::WpCursorShapeManagerV1,
};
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
    glass_lab: bool,
    lab_scene: bool,
    lab_pos: [f32; 2],
    lab_drag: Option<[f32; 2]>,
    lab_bypass: bool,
    #[cfg(hks_liquid_rust_lab)]
    lab_refraction: u8,
    move_seat: Option<wl_seat::WlSeat>,
    move_top: Option<xdg_toplevel::XdgToplevel>,
    settings: Option<crate::settings::Settings>,
    notification: Option<crate::notifications::View>,
    layer: Option<LayerSurface>,
    surface: wl_surface::WlSurface,
    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    cursor_manager: Option<WpCursorShapeManagerV1>,
    cursor: Option<WpCursorShapeDeviceV1>,
    pointer_position: Option<[f64; 2]>,
    pointer_serial: u32,
    keymap: Option<xkbcommon::xkb::State>,
    monitors: std::collections::BTreeMap<u32, Monitor>,
    entered_outputs: Vec<u32>,
}
impl Preview {
    fn bind_monitor(
        &mut self,
        registry: &wl_registry::WlRegistry,
        name: u32,
        version: u32,
        qh: &QueueHandle<Self>,
    ) {
        if self.settings.is_none() || self.monitors.contains_key(&name) {
            return;
        }
        let proxy: wl_output::WlOutput = registry.bind(name, version.min(4), qh, name);
        self.monitors.insert(
            name,
            Monitor {
                proxy,
                size: None,
                rotated: false,
            },
        );
    }
    fn update_monitor(&mut self) {
        let size = self
            .entered_outputs
            .iter()
            .rev()
            .filter_map(|id| self.monitors.get(id))
            .chain(self.monitors.values())
            .find_map(|m| m.size.map(|[w, h]| if m.rotated { [h, w] } else { [w, h] }));
        if let Some(settings) = self.settings.as_mut() {
            self.dirty |= settings.set_wallpaper_output(size);
        }
    }
    fn hover(&mut self, p: Option<[f64; 2]>) {
        self.pointer_position = p;
        if self.lab_scene {
            if let (Some(pos), Some(grab)) = (p, self.lab_drag) {
                self.lab_pos = clamp_lab_pos(
                    self.size,
                    [pos[0] as f32 - grab[0], pos[1] as f32 - grab[1]],
                );
                self.dirty = true;
            }
            if p.is_none() {
                self.lab_drag = None;
            }
            if let (Some(_), Some(cursor)) = (p, &self.cursor) {
                cursor.set_shape(
                    self.pointer_serial,
                    if self.lab_drag.is_some() {
                        Shape::Grabbing
                    } else {
                        Shape::Grab
                    },
                );
            }
        } else if self.glass_lab && p.is_some() {
            if let Some(cursor) = &self.cursor {
                cursor.set_shape(self.pointer_serial, Shape::Grab);
            }
        }
        if let Some(n) = self.notification.as_mut() {
            if n.pointer(p) {
                self.dirty = true;
            }
            if let Some(cursor) = &self.cursor
                && p.is_some()
            {
                cursor.set_shape(
                    self.pointer_serial,
                    if n.clickable() {
                        Shape::Pointer
                    } else {
                        Shape::Default
                    },
                );
            }
        }
        if let Some(s) = self.settings.as_mut() {
            if s.pointer(self.size, p) {
                self.dirty = true;
            }
            if let Some(cursor) = &self.cursor
                && p.is_some()
            {
                cursor.set_shape(
                    self.pointer_serial,
                    if s.text_cursor() {
                        Shape::Text
                    } else if s.clickable() {
                        Shape::Pointer
                    } else {
                        Shape::Default
                    },
                );
            }
        }
    }
}
delegate_noop!(Preview: ignore WpCursorShapeManagerV1);
delegate_noop!(Preview: ignore WpCursorShapeDeviceV1);
impl Dispatch<wl_seat::WlSeat, ()> for Preview {
    fn event(
        s: &mut Self,
        seat: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(c),
        } = event
        {
            if c.contains(wl_seat::Capability::Pointer) {
                if s.pointer.is_none() {
                    let pointer = seat.get_pointer(qh, ());
                    s.cursor = s
                        .cursor_manager
                        .as_ref()
                        .map(|m| m.get_pointer(&pointer, qh, ()));
                    s.pointer = Some(pointer);
                }
            } else {
                if let Some(cursor) = s.cursor.take() {
                    cursor.destroy();
                }
                if let Some(pointer) = s.pointer.take() {
                    if pointer.version() >= 3 {
                        pointer.release();
                    }
                }
                s.hover(None);
            }
            if c.contains(wl_seat::Capability::Keyboard) {
                if s.keyboard.is_none() {
                    s.keyboard = Some(seat.get_keyboard(qh, ()));
                }
            } else if let Some(keyboard) = s.keyboard.take() {
                if keyboard.version() >= 3 {
                    keyboard.release();
                }
                s.keymap = None;
                if let Some(settings) = s.settings.as_mut() {
                    s.dirty |= settings.unfocus_search();
                }
            }
        }
    }
}
// Linux evdev button codes carried by wl_pointer. Support both the common
// side/extra buttons and devices exposing dedicated back/forward buttons.
fn mouse_history_direction(button: u32) -> Option<bool> {
    match button {
        0x113 | 0x116 => Some(false),
        0x114 | 0x115 => Some(true),
        _ => None,
    }
}
fn keyboard_history_direction(key: u32, alt: bool) -> Option<bool> {
    match key {
        158 => Some(false),
        159 => Some(true),
        105 if alt => Some(false),
        106 if alt => Some(true),
        _ => None,
    }
}
fn settings_input_debug() -> bool {
    std::env::var_os("HKS_SETTINGS_INPUT_DEBUG").is_some()
}
impl Dispatch<wl_pointer::WlPointer, ()> for Preview {
    fn event(
        s: &mut Self,
        p: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if s.pointer.as_ref() != Some(p) {
            return;
        }
        match event {
            wl_pointer::Event::Enter {
                serial,
                surface,
                surface_x,
                surface_y,
            } if surface == s.surface => {
                s.pointer_serial = serial;
                s.hover(Some([surface_x, surface_y]));
            }
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } if s.pointer_position.is_some() || s.lab_drag.is_some() => {
                s.hover(Some([surface_x, surface_y]))
            }
            wl_pointer::Event::Leave { surface, .. } if surface == s.surface => s.hover(None),
            wl_pointer::Event::Axis {
                axis: WEnum::Value(wl_pointer::Axis::VerticalScroll),
                value,
                ..
            } => {
                if let (Some(settings), Some(pos)) = (s.settings.as_mut(), s.pointer_position) {
                    if settings.scroll_sidebar(s.size, pos, value as f32) {
                        s.dirty = true;
                    }
                }
                s.hover(s.pointer_position);
            }
            wl_pointer::Event::Button {
                button: 0x110,
                state: WEnum::Value(wl_pointer::ButtonState::Pressed),
                serial,
                ..
            } => {
                if s.lab_scene {
                    if let Some(pos) = s.pointer_position {
                        // Never hand the primary-button grab to the compositor in
                        // the test scene. Even a click outside the subtle lens
                        // centers it under the cursor and starts dragging.
                        if !lab_contains(s.lab_pos, pos) {
                            s.lab_pos = clamp_lab_pos(
                                s.size,
                                [pos[0] as f32 - 120.0, pos[1] as f32 - 48.0],
                            );
                        }
                        s.lab_drag =
                            Some([pos[0] as f32 - s.lab_pos[0], pos[1] as f32 - s.lab_pos[1]]);
                        s.dirty = true;
                        if std::env::var_os("HKS_GLASS_LAB_DEBUG").is_some() {
                            eprintln!("[glass-lab] press={pos:?} lens={:?}", s.lab_pos);
                        }
                    }
                    s.hover(s.pointer_position);
                    return;
                }
                if s.glass_lab {
                    if let (Some(top), Some(seat)) = (&s.move_top, &s.move_seat) {
                        top._move(seat, serial);
                    }
                    return;
                }
                if let (Some(n), Some(pos)) = (s.notification.as_ref(), s.pointer_position) {
                    n.click(pos);
                }
                if let (Some(settings), Some(pos)) = (s.settings.as_mut(), s.pointer_position) {
                    settings.activate(s.size, pos);
                    s.dirty = true;
                }
            }
            wl_pointer::Event::Button {
                button: 0x110,
                state: WEnum::Value(wl_pointer::ButtonState::Released),
                ..
            } => {
                if s.lab_scene {
                    s.lab_drag = None;
                    s.hover(s.pointer_position);
                }
                if let Some(settings) = s.settings.as_mut() {
                    s.dirty |= settings.release();
                }
            }
            wl_pointer::Event::Button {
                button,
                state: WEnum::Value(wl_pointer::ButtonState::Pressed),
                serial,
                ..
            } => {
                if s.lab_scene && button == 0x112 {
                    s.lab_drag = None;
                    if let (Some(top), Some(seat)) = (&s.move_top, &s.move_seat) {
                        top._move(seat, serial);
                    }
                    return;
                }
                if s.glass_lab && button == 0x111 {
                    s.closed = true;
                    return;
                }
                // wl_pointer delivers button events for the focused surface;
                // do not depend on a cached motion coordinate to navigate.
                if let Some(settings) = s.settings.as_mut() {
                    let direction = mouse_history_direction(button);
                    let moved = direction
                        .is_some_and(|forward| settings.history_navigation(forward, s.size));
                    if settings_input_debug() {
                        eprintln!(
                            "[settings-input] mouse button={button} (0x{button:x}) direction={direction:?} navigated={moved}"
                        );
                    }
                    if moved {
                        s.dirty = true;
                        s.hover(s.pointer_position);
                    }
                }
            }
            _ => {}
        }
    }
}
impl Dispatch<wl_keyboard::WlKeyboard, ()> for Preview {
    fn event(
        s: &mut Self,
        k: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if s.keyboard.as_ref() != Some(k) {
            return;
        }
        use xkbcommon::xkb;
        match event {
            wl_keyboard::Event::Keymap {
                format: WEnum::Value(wl_keyboard::KeymapFormat::XkbV1),
                fd,
                size,
            } => {
                let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
                s.keymap = unsafe {
                    xkb::Keymap::new_from_fd(
                        &context,
                        fd,
                        size as usize,
                        xkb::KEYMAP_FORMAT_TEXT_V1,
                        xkb::KEYMAP_COMPILE_NO_FLAGS,
                    )
                }
                .ok()
                .flatten()
                .map(|map| xkb::State::new(&map));
            }
            wl_keyboard::Event::Modifiers {
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
                ..
            } => {
                if let Some(state) = s.keymap.as_mut() {
                    state.update_mask(mods_depressed, mods_latched, mods_locked, 0, 0, group);
                }
            }
            wl_keyboard::Event::Leave { surface, .. } if surface == s.surface => {
                if let Some(settings) = s.settings.as_mut() {
                    s.dirty |= settings.unfocus_search();
                    s.dirty |= settings.close_sound_menu();
                }
            }
            wl_keyboard::Event::Key {
                key,
                state: WEnum::Value(wl_keyboard::KeyState::Pressed),
                ..
            } => {
                if let Some(settings) = s.settings.as_mut() {
                    let alt = s.keymap.as_ref().is_some_and(|state| {
                        state.mod_name_is_active(xkb::MOD_NAME_ALT, xkb::STATE_MODS_EFFECTIVE)
                    });
                    let direction = keyboard_history_direction(key, alt);
                    if let Some(forward) = direction {
                        let moved = settings.history_navigation(forward, s.size);
                        s.dirty |= moved;
                        if settings_input_debug() {
                            eprintln!(
                                "[settings-input] keyboard key={key} alt={alt} direction={direction:?} navigated={moved}"
                            );
                        }
                        return;
                    }
                    if settings_input_debug() {
                        eprintln!("[settings-input] keyboard key={key} alt={alt}");
                    }
                    if settings.wallpaper_editor_key(key) {
                        s.dirty = true;
                        return;
                    }
                    if settings.sound_menu_key(s.size, key) {
                        s.dirty = true;
                        return;
                    }
                    if settings.search_focused() {
                        let text = s
                            .keymap
                            .as_ref()
                            .map(|state| state.key_get_utf8((key + 8).into()))
                            .unwrap_or_default();
                        let ctrl = s.keymap.as_ref().is_some_and(|state| {
                            state.mod_name_is_active(xkb::MOD_NAME_CTRL, xkb::STATE_MODS_EFFECTIVE)
                        });
                        match key {
                            1 => {
                                settings.unfocus_search();
                            }
                            14 => settings.edit_search("", true, false),
                            28 | 96 => settings.submit_search(s.size),
                            103 | 108 => settings.navigate(key == 103, s.size),
                            30 if ctrl => settings.edit_search("", false, true),
                            _ if !ctrl => settings.edit_search(&text, false, false),
                            _ => {}
                        }
                        s.dirty = true;
                    } else if key == 103 || key == 108 {
                        settings.navigate(key == 103, s.size);
                        s.dirty = true;
                    }
                } else if key == 1 {
                    s.closed = true;
                } else if s.lab_scene && key == 57 {
                    s.lab_bypass = !s.lab_bypass;
                    s.dirty = true;
                } else if s.lab_scene {
                    #[cfg(hks_liquid_rust_lab)]
                    if (2..=4).contains(&key) {
                        s.lab_refraction = (key - 1) as u8;
                        s.lab_bypass = false;
                        s.dirty = true;
                        return;
                    }
                    let delta = match key {
                        105 => [-12.0, 0.0],
                        106 => [12.0, 0.0],
                        103 => [0.0, -12.0],
                        108 => [0.0, 12.0],
                        _ => [0.0, 0.0],
                    };
                    if delta != [0.0, 0.0] {
                        s.lab_pos = clamp_lab_pos(
                            s.size,
                            [s.lab_pos[0] + delta[0], s.lab_pos[1] + delta[1]],
                        );
                        s.dirty = true;
                    }
                }
            }
            _ => {}
        }
    }
}
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Preview {
    fn event(
        s: &mut Self,
        r: &wl_registry::WlRegistry,
        e: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match e {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } if interface == "wl_output" => s.bind_monitor(r, name, version, qh),
            wl_registry::Event::GlobalRemove { name } => {
                if let Some(m) = s.monitors.remove(&name) {
                    if m.proxy.version() >= 3 {
                        m.proxy.release();
                    }
                }
                s.entered_outputs.retain(|id| *id != name);
                s.update_monitor();
            }
            _ => {}
        }
    }
}
delegate_layer!(Preview);
impl LayerShellHandler for Preview {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        self.closed = true;
    }
    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &LayerSurface,
        _: LayerSurfaceConfigure,
        _: u32,
    ) {
        self.configured = true;
        self.dirty = true;
    }
}
delegate_noop!(Preview: ignore wl_compositor::WlCompositor);
delegate_noop!(Preview: ignore wl_region::WlRegion);
delegate_noop!(Preview: ignore bg_surface::ExtBackgroundEffectSurfaceV1);
impl Dispatch<bg::ExtBackgroundEffectManagerV1, ()> for Preview {
    fn event(
        s: &mut Self,
        _: &bg::ExtBackgroundEffectManagerV1,
        e: bg::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let bg::Event::Capabilities { flags } = e {
            s.blur_supported = matches!(flags,WEnum::Value(v) if v.contains(bg::Capability::Blur));
            s.dirty = true;
        }
    }
}
impl Dispatch<wl_output::WlOutput, u32> for Preview {
    fn event(
        s: &mut Self,
        _: &wl_output::WlOutput,
        e: wl_output::Event,
        id: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(m) = s.monitors.get_mut(id) else {
            return;
        };
        match e {
            wl_output::Event::Mode {
                flags: WEnum::Value(flags),
                width,
                height,
                ..
            } if flags.contains(wl_output::Mode::Current) && width > 0 && height > 0 => {
                m.size = Some([width as u32, height as u32])
            }
            wl_output::Event::Geometry {
                transform: WEnum::Value(t),
                ..
            } => {
                m.rotated = matches!(
                    t,
                    wl_output::Transform::_90
                        | wl_output::Transform::_270
                        | wl_output::Transform::Flipped90
                        | wl_output::Transform::Flipped270
                )
            }
            _ => return,
        }
        s.update_monitor();
    }
}
impl Dispatch<wl_surface::WlSurface, ()> for Preview {
    fn event(
        s: &mut Self,
        surface: &wl_surface::WlSurface,
        e: wl_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if surface != &s.surface {
            return;
        }
        match e {
            wl_surface::Event::Enter { output } => {
                if let Some(id) = s
                    .monitors
                    .iter()
                    .find_map(|(id, m)| (m.proxy == output).then_some(*id))
                {
                    s.entered_outputs.retain(|n| *n != id);
                    s.entered_outputs.push(id);
                    s.update_monitor();
                }
            }
            wl_surface::Event::Leave { output } => {
                if let Some(id) = s
                    .monitors
                    .iter()
                    .find_map(|(id, m)| (m.proxy == output).then_some(*id))
                {
                    s.entered_outputs.retain(|n| *n != id);
                    s.update_monitor();
                }
            }
            _ => {}
        }
    }
}
delegate_noop!(Preview: ignore wp_viewporter::WpViewporter);
delegate_noop!(Preview: ignore wp_viewport::WpViewport);
delegate_noop!(Preview: ignore wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1);
impl Dispatch<xdg_wm_base::XdgWmBase, ()> for Preview {
    fn event(
        _: &mut Self,
        p: &xdg_wm_base::XdgWmBase,
        e: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = e {
            p.pong(serial);
        }
    }
}
impl Dispatch<xdg_surface::XdgSurface, ()> for Preview {
    fn event(
        s: &mut Self,
        p: &xdg_surface::XdgSurface,
        e: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = e {
            p.ack_configure(serial);
            s.size = s.spec.constrain(s.pending);
            if s.lab_scene {
                s.lab_pos = clamp_lab_pos(s.size, s.lab_pos);
            }
            s.configured = true;
            if s.settings.is_some() {
                s.hover(s.pointer_position);
            }
            s.dirty = true;
        }
    }
}
impl Dispatch<xdg_toplevel::XdgToplevel, ()> for Preview {
    fn event(
        s: &mut Self,
        _: &xdg_toplevel::XdgToplevel,
        e: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match e {
            xdg_toplevel::Event::Configure { width, height, .. } => {
                if width > 0 {
                    s.pending[0] = width as u32;
                }
                if height > 0 {
                    s.pending[1] = height as u32;
                }
            }
            xdg_toplevel::Event::Close => s.closed = true,
            _ => {}
        }
    }
}
impl Dispatch<wp_fractional_scale_v1::WpFractionalScaleV1, ()> for Preview {
    fn event(
        s: &mut Self,
        _: &wp_fractional_scale_v1::WpFractionalScaleV1,
        e: wp_fractional_scale_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = e {
            if scale > 0 {
                s.scale = scale as f32 / 120.0;
                s.dirty = true;
                if s.settings.is_some() {
                    eprintln!(
                        "[settings-scale] preferred_scale raw={scale}, output_scale={:.3}",
                        s.scale
                    );
                }
            }
        }
    }
}

fn panel(rect: [f32; 4], fill: [f32; 4]) -> Panel {
    Panel {
        rect,
        radius: 27.0,
        transition: 1.0,
        fill,
        outline: [1.0, 1.0, 1.0, 0.22],
        outline_width: 0.9,
        opacity: 1.0,
        shadow_softness: 0.0,
        glass: 0.0,
    }
}
fn preview_scene(size: [u32; 2]) -> LayerNode {
    let [w, h] = size.map(|n| n as f32);
    let mut root = LayerNode {
        panel: Some(panel([0.0, 0.0, w, h], [0.06, 0.06, 0.07, 0.55])),
        mask_to_panel: true,
        ..Default::default()
    };
    if let Some(layout) = horizontal_split([w, h], 16.0, 12.0, 200.0, 1.0) {
        let mut sidebar = LayerNode {
            panel: Some(panel(layout.sidebar.0, [0.18, 0.18, 0.19, 0.48])),
            mask_to_panel: true,
            ..Default::default()
        };
        let rows = vertical_rows(layout.sidebar, 14.0, 32.0, 10.0, 5);
        for ((r, name), icon) in rows
            .into_iter()
            .zip(["Settings", "Launcher", "Language", "Appearance", "About"])
            .zip([
                "preferences-system",
                "system-search",
                "preferences-desktop-locale",
                "preferences-desktop-theme",
                "help-about",
            ])
        {
            let [x, y, w, h] = r.0;
            sidebar.children.push(LayerNode {
                clip: Some(r),
                label: Some(Label {
                    text: name.into(),
                    rect: Rect([x + 28.0, y + 8.0, w - 28.0, h]),
                    font_size: 16.0,
                    color: [240, 240, 240, 255],
                    input_caret: None,
                    row_align: 0,
                    align_right: false,
                }),
                icon: Some(SceneIcon {
                    name: icon.into(),
                    rect: Rect([x, y + 8.0, 18.0, 18.0]),
                    opacity: 1.0,
                }),
                ..Default::default()
            });
        }
        let [x, y, cw, ch] = layout.content.0;
        let content = LayerNode {
            transform: Transform {
                origin: [x, y],
                opacity: 0.85,
                ..Default::default()
            },
            panel: Some(panel([0.0, 0.0, cw, ch], [0.18, 0.18, 0.19, 0.48])),
            mask_to_panel: true,
            children: vec![
                LayerNode {
                    label: Some(Label {
                        text: "Scene composition".into(),
                        rect: Rect([20.0, 22.0, (cw - 40.0).max(1.0), 32.0]),
                        font_size: 18.0,
                        color: [255; 4],
                        input_caret: None,
                        row_align: 0,
                        align_right: false,
                    }),
                    ..Default::default()
                },
                LayerNode {
                    panel: Some(panel(
                        [cw * 0.12, ch * 0.15, cw * 0.55, ch * 0.55],
                        [0.3, 0.45, 0.65, 0.8],
                    )),
                    ..Default::default()
                },
                LayerNode {
                    panel: Some(panel(
                        [cw * 0.37, ch * 0.35, cw * 0.73, ch * 0.75],
                        [0.45, 0.3, 0.65, 0.8],
                    )),
                    ..Default::default()
                },
                LayerNode {
                    label: Some(Label {
                        text: "Clipped text inside group".into(),
                        rect: Rect([cw * 0.65, ch * 0.60, 260.0, 40.0]),
                        font_size: 20.0,
                        color: [255; 4],
                        input_caret: None,
                        row_align: 0,
                        align_right: false,
                    }),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        root.children.extend([sidebar, content]);
    }
    root
}

const GLASS_LAB_SIZE: [u32; 2] = [240, 96];
const LAB_SCENE_SIZE: [u32; 2] = [880, 520];
fn clamp_lab_pos(size: [u32; 2], pos: [f32; 2]) -> [f32; 2] {
    [
        pos[0].clamp(0.0, (size[0] as f32 - 240.0).max(0.0)),
        pos[1].clamp(0.0, (size[1] as f32 - 96.0).max(0.0)),
    ]
}
fn lab_contains(pos: [f32; 2], point: [f64; 2]) -> bool {
    let x = point[0] as f32 - pos[0] - 120.0;
    let y = point[1] as f32 - pos[1] - 48.0;
    (x.abs() - 72.0).max(0.0).powi(2) + y * y <= 48.0 * 48.0
}
fn lab_panel(rect: [f32; 4], radius: f32, fill: [f32; 4]) -> LayerNode {
    LayerNode {
        panel: Some(Panel {
            rect,
            radius,
            transition: 0.0,
            fill,
            outline: [0.0; 4],
            outline_width: 0.0,
            opacity: 1.0,
            shadow_softness: 0.0,
            glass: 0.0,
        }),
        ..Default::default()
    }
}
fn lab_text(rect: [f32; 4], text: &str, font_size: f32, color: [u8; 4]) -> LayerNode {
    LayerNode {
        label: Some(Label {
            text: text.into(),
            rect: Rect(rect),
            font_size,
            color,
            input_caret: None,
            row_align: 0,
            align_right: false,
        }),
        ..Default::default()
    }
}
fn lab_test_scene(size: [u32; 2], pos: [f32; 2], bypass: bool) -> LayerNode {
    let [w, h] = size.map(|n| n as f32);
    let mut root = lab_panel([0.0, 0.0, w, h], 0.0, [0.91, 0.92, 0.94, 1.0]);
    // The isolated target contains the real painter-ordered background,
    // including lines and text. Glass snapshots this target before drawing.
    root.mask_to_panel = true;
    let palette = [
        [0.88, 0.22, 0.27, 1.0],
        [0.98, 0.61, 0.16, 1.0],
        [0.20, 0.66, 0.49, 1.0],
        [0.12, 0.54, 0.87, 1.0],
        [0.39, 0.29, 0.76, 1.0],
    ];
    let tile = w / 5.0;
    for (i, color) in palette.into_iter().enumerate() {
        root.children.push(lab_panel(
            [i as f32 * tile, 0.0, tile, h * 0.33],
            0.0,
            color,
        ));
    }
    root.children.push(lab_panel(
        [0.0, h * 0.66, w, h * 0.34],
        0.0,
        [0.065, 0.075, 0.095, 1.0],
    ));
    // Fine ruler and regular grid reveal discontinuities and lens warping.
    for i in 1..(w / 24.0) as usize {
        root.children.push(lab_panel(
            [i as f32 * 24.0, 0.0, 1.0, h * 0.66],
            0.0,
            [0.08, 0.12, 0.19, 0.30],
        ));
        root.children.push(lab_panel(
            [i as f32 * 24.0, h * 0.66, 1.0, h * 0.34],
            0.0,
            [0.86, 0.90, 1.0, 0.22],
        ));
    }
    for i in 1..(h / 24.0) as usize {
        let y = i as f32 * 24.0;
        root.children.push(lab_panel(
            [0.0, y, w, 1.0],
            0.0,
            if y < h * 0.66 {
                [0.08, 0.12, 0.19, 0.26]
            } else {
                [0.86, 0.90, 1.0, 0.22]
            },
        ));
    }
    root.children.push(lab_text(
        [26.0, h * 0.40, w - 52.0, 58.0],
        "Liquid Glass",
        44.0,
        [18, 22, 32, 255],
    ));
    root.children.push(lab_text(
        [27.0, h * 0.53, w - 54.0, 32.0],
        "ABCDEFGHIJKLM  0123456789  /  Refraction",
        22.0,
        [18, 22, 32, 255],
    ));
    root.children.push(lab_text(
        [26.0, h * 0.73, w - 52.0, 46.0],
        "Optical test / 0123456789",
        32.0,
        [245, 247, 255, 255],
    ));
    root.children.push(lab_text(
        [26.0, h - 38.0, w - 52.0, 24.0],
        if bypass {
            "SPACE: refraction OFF   ·   LMB: lens   ·   MMB: window"
        } else {
            "SPACE: refraction ON   ·   LMB: lens   ·   MMB: window"
        },
        15.0,
        [230, 235, 245, 255],
    ));
    let [x, y] = clamp_lab_pos(size, pos);
    let mut lens = lab_panel([x, y, 240.0, 96.0], 48.0, [1.0, 1.0, 1.0, 0.035]);
    if let Some(p) = lens.panel.as_mut() {
        // 1.0 is reserved for the lab's zero-blur texture sampling path.
        p.glass = if bypass { 0.0 } else { 1.0 };
        if bypass {
            p.outline = [1.0, 1.0, 1.0, 0.42];
            p.outline_width = 0.8;
        }
    }
    root.children.push(lens);
    root
}
fn glass_lab_scene(size: [u32; 2], flat: bool, optical: bool) -> LayerNode {
    let [w, h] = size.map(|n| n as f32);
    // A clear lens, not an opaque grey sheet. The real backdrop is supplied
    // by the compositor. Keep the original flat reference available.
    let p = Panel {
        rect: [0.0, 0.0, w, h],
        radius: h * 0.5,
        transition: 0.0,
        fill: [1.0, 1.0, 1.0, if flat { 0.28 } else { 0.035 }],
        outline: [0.0; 4],
        outline_width: 0.0,
        opacity: 1.0,
        shadow_softness: 0.0,
        glass: if !flat && !optical { 1.0 } else { 0.0 },
    };
    LayerNode {
        panel: Some(p),
        ..Default::default()
    }
}
pub fn run_glass_lab() {
    run_window(false, None, true);
}
pub fn run_preview() {
    run_window(false, None, false);
}
pub fn run_settings() {
    eprintln!("hks-shell: settings glass revision continuous-scroll-v3");
    run_window(true, None, false);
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
        run_window(false, Some(view), false);
    }
}
fn run_window(settings: bool, notification: Option<crate::notifications::View>, glass_lab: bool) {
    let banner = notification.is_some();
    let lab_scene = glass_lab && std::env::args().any(|a| a == "--glass-lab-scene");
    let lab_flat = glass_lab && std::env::args().any(|a| a == "--glass-lab-flat");
    let lab_optical = if glass_lab && !lab_flat && !lab_scene {
        match crate::system_glass::apply_lab() {
            Ok(true) => {
                eprintln!(
                    "[glass-lab] optical rule validated; blur=false, region=unset, real framebuffer refraction requested"
                );
                true
            }
            Ok(false) => {
                eprintln!(
                    "[glass-lab] WARNING: compositor validator rejected the liquid-glass rule. This is only transparent glass with a client rim, NOT refraction. Use a running Niri-glass-compatible compositor and matching HKS_NIRI_BIN."
                );
                false
            }
            Err(e) => {
                eprintln!(
                    "[glass-lab] scoped compositor rule unavailable: {e}; using client rim without blur"
                );
                false
            }
        }
    } else {
        false
    };
    let mut spec = WindowSpec::settings();
    if let Some(n) = notification.as_ref() {
        spec.initial = n.size();
        spec.minimum = [1, 1];
        spec.resizable = false;
    }
    if settings {
        spec.initial = crate::settings::INITIAL;
        spec.minimum = crate::settings::MINIMUM;
    }
    if glass_lab {
        let size = if lab_scene {
            LAB_SCENE_SIZE
        } else {
            GLASS_LAB_SIZE
        };
        spec.initial = size;
        spec.minimum = size;
        spec.resizable = false;
    }
    let conn = Connection::connect_to_env().expect("Wayland connection");
    let (globals, mut events) = registry_queue_init::<Preview>(&conn).expect("registry");
    let qh = events.handle();
    let compositor: wl_compositor::WlCompositor = globals.bind(&qh, 1..=6, ()).expect("compositor");
    let wm: Option<xdg_wm_base::XdgWmBase> = if banner {
        None
    } else {
        Some(globals.bind(&qh, 1..=6, ()).expect("xdg shell"))
    };
    let layer_shell = if banner {
        Some(LayerShell::bind(&globals, &qh).expect("layer shell"))
    } else {
        None
    };
    let viewporter: wp_viewporter::WpViewporter = globals.bind(&qh, 1..=1, ()).expect("viewporter");
    let fs_manager: Option<wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1> =
        globals.bind(&qh, 1..=1, ()).ok();
    let bg_manager: Option<bg::ExtBackgroundEffectManagerV1> = globals.bind(&qh, 1..=1, ()).ok();
    let surface = compositor.create_surface(&qh, ());
    let viewport = viewporter.get_viewport(&surface, &qh, ());
    let fractional = fs_manager
        .as_ref()
        .map(|m| m.get_fractional_scale(&surface, &qh, ()));
    if settings && fractional.is_none() {
        eprintln!("[settings-scale] fractional scale protocol unavailable; initial scale 1.0");
    }
    let xdg = wm.as_ref().map(|wm| wm.get_xdg_surface(&surface, &qh, ()));
    let top = xdg.as_ref().map(|xdg| xdg.get_toplevel(&qh, ()));
    if let Some(top) = top.as_ref() {
        top.set_title(
            if lab_scene {
                "hks-shell — Refraction Lab"
            } else if glass_lab {
                "hks-shell — Glass Lab"
            } else if settings {
                "hks-shell — Settings"
            } else {
                "hks-shell — Scene Preview"
            }
            .into(),
        );
        top.set_app_id(
            if lab_scene {
                "hks-shell-glass-lab-scene"
            } else if glass_lab {
                if lab_flat {
                    "hks-shell-glass-lab"
                } else {
                    "hks-shell-glass-lab-liquid"
                }
            } else if settings {
                "hks-shell-settings"
            } else {
                "hks-shell-scene-preview"
            }
            .into(),
        );
        top.set_min_size(spec.minimum[0] as i32, spec.minimum[1] as i32);
        // Fixed-size xdg-toplevels open floating by default in Niri.
        if glass_lab {
            top.set_max_size(spec.initial[0] as i32, spec.initial[1] as i32);
        }
    }
    let layer = layer_shell.as_ref().map(|shell| {
        let layer = shell.create_layer_surface(
            &qh,
            surface.clone(),
            Layer::Overlay,
            Some("hks-shell-notifications"),
            None,
        );
        layer.set_anchor(notification_anchor(
            notification.as_ref().map_or("top-right", |n| n.position()),
        ));
        layer.set_margin(0, 0, 0, 0);
        layer.set_exclusive_zone(0);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        layer.set_size(spec.initial[0], spec.initial[1]);
        layer
    });
    let cursor_manager: Option<WpCursorShapeManagerV1> = if settings || banner || glass_lab {
        globals.bind(&qh, 1..=1, ()).ok()
    } else {
        None
    };
    let _seat: Option<wl_seat::WlSeat> = if settings || banner || glass_lab {
        globals.bind(&qh, 1..=8, ()).ok()
    } else {
        None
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
        glass_lab,
        lab_scene,
        lab_pos: [310.0, 145.0],
        lab_drag: None,
        lab_bypass: false,
        #[cfg(hks_liquid_rust_lab)]
        lab_refraction: 3,
        move_seat: if glass_lab { _seat.clone() } else { None },
        move_top: if glass_lab { top.clone() } else { None },
        settings: settings.then(|| {
            if std::env::args().any(|a| a == "--notification-center") {
                crate::settings::Settings::notification_center()
            } else {
                crate::settings::Settings::default()
            }
        }),
        notification,
        layer,
        surface: surface.clone(),
        pointer: None,
        keyboard: None,
        cursor_manager,
        cursor: None,
        pointer_position: None,
        pointer_serial: 0,
        keymap: None,
        monitors: Default::default(),
        entered_outputs: Vec::new(),
    };
    for g in globals.contents().clone_list() {
        if g.interface == "wl_output" {
            state.bind_monitor(globals.registry(), g.name, g.version, &qh);
        }
    }
    if let Some(layer) = state.layer.as_ref() {
        layer.commit();
    } else {
        surface.commit();
    }
    while !state.configured && !state.closed {
        events
            .blocking_dispatch(&mut state)
            .expect("initial configure");
    }
    if state.closed {
        return;
    }
    let instance = crate::renderer::gpu_instance();
    let raw_display = RawDisplayHandle::Wayland(WaylandDisplayHandle::new(
        NonNull::new(conn.backend().display_ptr() as *mut c_void).unwrap(),
    ));
    let raw_window = RawWindowHandle::Wayland(WaylandWindowHandle::new(
        NonNull::new(surface.id().as_ptr() as *mut c_void).unwrap(),
    ));
    let gpu_surface = unsafe {
        instance
            .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                raw_display_handle: Some(raw_display),
                raw_window_handle: raw_window,
            })
            .expect("GPU surface")
    };
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::LowPower,
        compatible_surface: Some(&gpu_surface),
        force_fallback_adapter: false,
        apply_limit_buckets: false,
    }))
    .expect("GPU adapter");
    // Downlevel defaults cap 2D textures below common desktop resolutions.
    // Request the adapter's actual 2D limit while retaining other defaults.
    let mut limits = wgpu::Limits::downlevel_defaults();
    limits.max_texture_dimension_2d = adapter.limits().max_texture_dimension_2d;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some(if settings {
            "settings window"
        } else {
            "scene preview"
        }),
        required_features: wgpu::Features::empty(),
        required_limits: limits,
        experimental_features: Default::default(),
        memory_hints: crate::renderer::memory_hints(),
        trace: wgpu::Trace::Off,
    }))
    .expect("GPU device");
    let caps = gpu_surface.get_capabilities(&adapter);
    let format = caps
        .formats
        .iter()
        .copied()
        .find(|f| {
            matches!(
                f,
                wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm
            )
        })
        .unwrap_or(caps.formats[0]);
    // liquid-rust requires linear-colour sampling and an sRGB or float target.
    #[cfg(hks_liquid_rust_lab)]
    let format = if lab_scene {
        caps.formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .expect("liquid-rust lab requires an sRGB surface format")
    } else {
        format
    };
    let mut config = gpu_surface
        .get_default_config(&adapter, 1, 1)
        .expect("surface configuration");
    config.format = format;
    config.alpha_mode = caps
        .alpha_modes
        .iter()
        .copied()
        .find(|m| *m == wgpu::CompositeAlphaMode::PreMultiplied)
        .unwrap_or(caps.alpha_modes[0]);
    if banner {
        eprintln!(
            "[notifications] surface alpha mode {:?}; available {:?}",
            config.alpha_mode, caps.alpha_modes
        );
        surface.set_opaque_region(None);
    }
    if glass_lab {
        surface.set_opaque_region(None);
        eprintln!("[glass-lab] drag with left mouse button; Esc or right click closes");
    }
    config.present_mode = wgpu::PresentMode::Fifo;
    let mut renderer = GroupRenderer::new(&device, &queue, format);
    #[cfg(hks_liquid_rust_lab)]
    let mut liquid_lab = lab_scene.then(|| crate::liquid_lab::LiquidLab::new(&device, format));
    #[cfg(hks_liquid_rust_lab)]
    if lab_scene {
        eprintln!(
            "[glass-lab] liquid-rust 0.2.6; strong refraction=1.0 depth=40 frost=1.8; continuous corners and SSAA 2x2 (if supported). Keys 1/2/3: strength; Space: bypass"
        );
    }
    let mut effect = None;
    let mut blur_size = None;
    let mut banner_regions: Option<(Vec<[i32; 4]>, Vec<[i32; 4]>)> = None;
    let mut applied = None;
    let intro = crate::animation::Track::new(
        0.0,
        1.0,
        std::time::Instant::now(),
        std::time::Duration::from_millis(220),
    );
    while !state.closed {
        let mut scrolled = false;
        if let Some(s) = state.settings.as_mut() {
            state.dirty |= s.poll_sound();
            state.dirty |= s.poll_toggles();
            state.dirty |= s.poll_system_theme();
            state.dirty |= s.poll_theme_animation();
            state.dirty |= s.poll_notifications();
            state.dirty |= s.poll_displays();
            state.dirty |= s.poll_wallpaper();
            scrolled = s.poll_scroll(state.size);
            state.dirty |= scrolled;
        }
        if scrolled {
            state.hover(state.pointer_position);
        }
        if let Some(n) = state.notification.as_mut() {
            let previous = n.position().to_owned();
            state.dirty |= n.poll();
            if n.finished() {
                break;
            }
            if previous != n.position() {
                if let Some(layer) = state.layer.as_ref() {
                    layer.set_anchor(notification_anchor(n.position()));
                    layer.commit();
                }
            }
            let size = n.size();
            if size != state.size {
                state.size = size;
                state.dirty = true;
                if let Some(layer) = state.layer.as_ref() {
                    layer.set_size(size[0], size[1]);
                    layer.commit();
                }
            }
        }
        let (opacity, settled) = if let Some(n) = state.notification.as_ref() {
            n.opacity()
        } else if settings || glass_lab {
            (1.0, true)
        } else {
            intro.sample(std::time::Instant::now())
        };
        if !settled {
            state.dirty = true;
        }
        if state.dirty {
            let frame_start = std::time::Instant::now();
            let limit = device.limits().max_texture_dimension_2d;
            let raster_scale = preview_raster_scale(state.size, state.scale, limit);
            let context =
                RenderContext::new(state.size[0], state.size[1], state.scale, raster_scale);
            if applied != Some(context.buffer) {
                eprintln!(
                    "scene preview: logical={}x{}, buffer={}x{}, output_scale={:.3}, raster_scale={:.3}, GPU limit={limit}",
                    state.size[0],
                    state.size[1],
                    context.buffer.0,
                    context.buffer.1,
                    state.scale,
                    raster_scale
                );
            }
            if applied != Some(context.buffer) {
                config.width = context.buffer.0;
                config.height = context.buffer.1;
                gpu_surface.configure(&device, &config);
                applied = Some(context.buffer);
            }
            // Niri-glass treats an explicitly empty blur region as a veto
            // on *all* backdrop processing, including refraction. When the
            // validated optical rule is available, leave the region UNSET:
            // the compositor clips its unblurred framebuffer to window geometry.
            if state.blur_supported && effect.is_none() && !lab_optical {
                effect = bg_manager
                    .as_ref()
                    .map(|m| m.get_background_effect(&surface, &qh, ()));
                blur_size = None;
                banner_regions = None;
            }
            if !state.blur_supported {
                if let Some(e) = effect.take() {
                    e.destroy();
                }
                blur_size = None;
            }
            if let Some(n) = state.notification.as_ref() {
                let next = (n.regions(false), n.regions(true));
                if banner_regions.as_ref() != Some(&next) {
                    let input = compositor.create_region(&qh, ());
                    for &[x, y, w, h] in &next.0 {
                        input.add(x, y, w, h);
                    }
                    surface.set_input_region(Some(&input));
                    input.destroy();
                    if let Some(e) = effect.as_ref() {
                        let blur = compositor.create_region(&qh, ());
                        for &[x, y, w, h] in &next.1 {
                            blur.add(x, y, w, h);
                        }
                        e.set_blur_region(Some(&blur));
                        blur.destroy();
                    }
                    banner_regions = Some(next);
                }
            } else if blur_size != Some(state.size) {
                let [w, h] = state.size;
                let region = compositor.create_region(&qh, ());
                if lab_scene {
                    region.add(0, 0, w as i32, h as i32);
                    surface.set_input_region(Some(&region));
                    surface.set_opaque_region(Some(&region));
                    if let Some(e) = effect.as_ref() {
                        let empty = compositor.create_region(&qh, ());
                        e.set_blur_region(Some(&empty));
                        empty.destroy();
                    }
                } else if glass_lab {
                    // Only the capsule intercepts input. Optical mode never
                    // creates the background-effect protocol object; its KDL
                    // rule disables blur but keeps the optical pass enabled.
                    // Flat / unsupported fallback explicitly suppresses blur.
                    let radius = h as f32 * 0.5;
                    let curve = crate::geometry::Curve::for_rect(0.0, radius, w as f32, h as f32);
                    for [x, y, rw, rh] in curve.region_at(
                        (w as f32, h as f32),
                        (w as i32, h as i32),
                        (1.0, 1.0),
                        radius,
                        [w as f32 * 0.5, h as f32 * 0.5],
                    ) {
                        region.add(x, y, rw, rh);
                    }
                    surface.set_input_region(Some(&region));
                    surface.set_opaque_region(None);
                    if let Some(e) = effect.as_ref() {
                        let empty = compositor.create_region(&qh, ());
                        e.set_blur_region(Some(&empty));
                        empty.destroy();
                    }
                } else if settings {
                    // Input follows the entire rounded window, independent
                    // of the sidebar-only background effect.
                    let window = crate::settings::window_regions(state.size);
                    for &[x, y, rw, rh] in &window {
                        region.add(x, y, rw, rh);
                    }
                    surface.set_input_region(Some(&region));
                    surface.set_opaque_region(None);
                    if let Some(e) = effect.as_ref() {
                        let blur = compositor.create_region(&qh, ());
                        for [x, y, rw, rh] in
                            crate::settings::sidebar_blur_regions(state.size, &window)
                        {
                            blur.add(x, y, rw, rh);
                        }
                        e.set_blur_region(Some(&blur));
                        blur.destroy();
                    }
                } else {
                    let curve = crate::geometry::Curve::for_height(1.0, 27.0, h as f32);
                    for [x, y, w, h] in curve.region_padded_axes(
                        (w as f32, h as f32),
                        (w as i32, h as i32),
                        (1.0, 1.0),
                        27.0,
                        [0.0, 0.0],
                    ) {
                        region.add(x, y, w, h);
                    }
                    if let Some(e) = effect.as_ref() {
                        e.set_blur_region(Some(&region));
                    }
                }
                region.destroy();
                blur_size = Some(state.size);
            }
            viewport.set_destination(state.size[0] as i32, state.size[1] as i32);
            if let Some(xdg) = xdg.as_ref() {
                xdg.set_window_geometry(0, 0, state.size[0] as i32, state.size[1] as i32);
            }
            match gpu_surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(frame)
                | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => {
                    let view = frame.texture.create_view(&Default::default());
                    let mut encoder = device.create_command_encoder(&Default::default());
                    let mut scene = if let Some(n) = state.notification.as_ref() {
                        n.scene(effect.is_some() && n.wants_blur())
                    } else if let Some(settings) = state.settings.as_ref() {
                        settings.scene(state.size)
                    } else if lab_scene {
                        lab_test_scene(state.size, state.lab_pos, state.lab_bypass)
                    } else if glass_lab {
                        glass_lab_scene(state.size, lab_flat, lab_optical)
                    } else {
                        preview_scene(state.size)
                    };
                    scene.transform.opacity = opacity;
                    #[cfg(hks_liquid_rust_lab)]
                    if let Some(lab) = liquid_lab.as_mut() {
                        // Same existing grid and input handling; replace only the lens.
                        scene.children.pop();
                        // Replace the footer so the active renderer and settings
                        // are unmistakable, including in screenshots.
                        scene.children.pop();
                        let [w, h] = state.size.map(|n| n as f32);
                        let status = if state.lab_bypass {
                            "liquid-rust | OFF | 1/2/3: strength | Space: compare".to_string()
                        } else {
                            format!(
                                "liquid-rust | Refraction {}/3 | Light frost | 1/2/3: strength",
                                state.lab_refraction
                            )
                        };
                        scene.children.push(lab_text(
                            [26.0, h - 38.0, w - 52.0, 24.0],
                            &status,
                            15.0,
                            [230, 235, 245, 255],
                        ));
                        lab.encode(
                            &device,
                            &queue,
                            &mut encoder,
                            &view,
                            &mut renderer,
                            &scene,
                            context,
                            state.lab_pos,
                            state.lab_bypass,
                            state.lab_refraction,
                        );
                    } else {
                        renderer.encode(&device, &queue, &mut encoder, &view, &scene, context);
                    }
                    #[cfg(not(hks_liquid_rust_lab))]
                    renderer.encode(&device, &queue, &mut encoder, &view, &scene, context);
                    queue.submit(Some(encoder.finish()));
                    queue.present(frame);
                    renderer.finish_text();
                    if settings && std::env::var_os("HKS_SETTINGS_PROFILE").is_some() {
                        eprintln!(
                            "[settings-frame] CPU wall {:.3} ms",
                            frame_start.elapsed().as_secs_f64() * 1000.0
                        );
                    }
                    state.dirty = !settled;
                }
                wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Outdated => {
                    applied = None;
                }
                _ => {
                    std::thread::sleep(std::time::Duration::from_millis(16));
                }
            }
        }
        let audio_active = state.settings.as_ref().is_some_and(|s| {
            s.sound_active()
                || s.wallpaper_pending()
                || s.scroll_animating()
                || s.toggles_animating()
                || s.notification_active()
                || s.displays_active()
                || s.system_theme_pending()
                || s.theme_animating()
        });
        if state.dirty || audio_active || banner || lab_scene {
            events
                .dispatch_pending(&mut state)
                .expect("preview dispatch");
            let _ = conn.flush();
            // Read close/resize events even while continuously animating.
            if let Some(guard) = events.prepare_read() {
                use rustix::event::{PollFd, PollFlags, Timespec, poll};
                use std::os::fd::AsFd;
                let fd = conn.as_fd();
                let mut fds = [PollFd::new(&fd, PollFlags::IN)];
                let timeout = Timespec {
                    tv_sec: 0,
                    tv_nsec: if state.dirty {
                        if banner { 2_000_000 } else { 0 }
                    } else if state.settings.as_ref().is_some_and(|s| {
                        s.sound_animating()
                            || s.scroll_animating()
                            || s.toggles_animating()
                            || s.notification_animating()
                            || s.displays_animating()
                            || s.theme_animating()
                    }) {
                        5_000_000
                    } else if state
                        .settings
                        .as_ref()
                        .is_some_and(|s| s.sound_pending() || s.wallpaper_pending())
                    {
                        16_000_000
                    } else if banner {
                        40_000_000
                    } else if lab_scene {
                        16_000_000
                    } else if state
                        .settings
                        .as_ref()
                        .is_some_and(|s| s.notification_active() || s.displays_active())
                    {
                        250_000_000
                    } else {
                        100_000_000
                    },
                };
                if poll(&mut fds, Some(&timeout)).is_ok()
                    && fds[0].revents().contains(PollFlags::IN)
                {
                    let _ = guard.read();
                }
            }
        } else {
            events
                .blocking_dispatch(&mut state)
                .expect("preview dispatch");
        }
    }
    drop(renderer);
    drop(gpu_surface);
    if let Some(e) = effect {
        e.destroy();
    }
    if let Some(f) = fractional {
        f.destroy();
    }
    if let Some(cursor) = state.cursor.take() {
        cursor.destroy();
    }
    if let Some(pointer) = state.pointer.take() {
        if pointer.version() >= 3 {
            pointer.release();
        }
    }
    if let Some(keyboard) = state.keyboard.take() {
        if keyboard.version() >= 3 {
            keyboard.release();
        }
    }
    viewport.destroy();
    if let Some(top) = top {
        top.destroy();
    }
    if let Some(xdg) = xdg {
        xdg.destroy();
    }
    if let Some(layer) = state.layer.take() {
        drop(layer);
    } else {
        surface.destroy();
    }
    if let Some(wm) = wm {
        wm.destroy();
    }
    let _ = conn.flush();
}

// Preserve logical geometry; only lower raster density if the actual device
// limit would otherwise be exceeded. The viewport maps back to logical size.
fn preview_raster_scale(size: [u32; 2], preferred: f32, limit: u32) -> f32 {
    let longest = size[0].max(size[1]).max(1) as f32;
    preferred.min(limit.max(1) as f32 / longest)
}
#[cfg(test)]
mod preview_tests {
    use super::*;
    #[test]
    fn glass_lab_is_a_single_unblurred_translucent_capsule() {
        let scene = glass_lab_scene(GLASS_LAB_SIZE, true, false);
        let p = scene.panel.unwrap();
        assert_eq!(p.rect, [0.0, 0.0, 240.0, 96.0]);
        assert_eq!(p.radius, 48.0);
        assert_eq!(p.glass, 0.0);
        assert_eq!(p.shadow_softness, 0.0);
        assert_eq!(p.outline_width, 0.0);
        assert!(p.fill[3] > 0.0 && p.fill[3] < 1.0);
        assert!(scene.children.is_empty());
    }
    #[test]
    fn liquid_lab_has_no_fake_backdrop_or_wide_tint() {
        let native = glass_lab_scene(GLASS_LAB_SIZE, false, true).panel.unwrap();
        let fallback = glass_lab_scene(GLASS_LAB_SIZE, false, false).panel.unwrap();
        assert!(native.fill[3] < 0.05);
        assert_eq!(native.glass, 0.0);
        assert_eq!(fallback.glass, 1.0);
        assert_eq!(native.outline_width, 0.0);
        assert_eq!(native.shadow_softness, 0.0);
    }
    #[test]
    fn local_lab_lens_is_clamped_and_has_real_backdrop_group() {
        assert_eq!(clamp_lab_pos(LAB_SCENE_SIZE, [900.0, -50.0]), [640.0, 0.0]);
        assert!(lab_contains([0.0, 0.0], [120.0, 48.0]));
        assert!(!lab_contains([0.0, 0.0], [0.0, 0.0]));
        let scene = lab_test_scene(LAB_SCENE_SIZE, [100.0, 90.0], false);
        assert!(scene.mask_to_panel);
        assert!(scene.children.len() > 5);
        let lens = scene.children.last().unwrap().panel.unwrap();
        assert_eq!(lens.glass, 1.0);
        assert_eq!(lens.rect, [100.0, 90.0, 240.0, 96.0]);
        assert_eq!(
            lab_test_scene(LAB_SCENE_SIZE, [100.0, 90.0], true)
                .children
                .last()
                .unwrap()
                .panel
                .unwrap()
                .glass,
            0.0
        );
    }
    #[test]
    fn native_scale_for_desktop_target() {
        assert_eq!(preview_raster_scale([3440, 1440], 1.0, 8192), 1.0);
        assert_eq!(preview_raster_scale([2867, 1200], 1.2, 8192), 1.2);
    }
    #[test]
    fn oversized_target_reduces_density_not_layout() {
        let scale = preview_raster_scale([10000, 5000], 1.2, 8192);
        let c = RenderContext::new(10000, 5000, 1.2, scale);
        assert_eq!(c.logical, (10000, 5000));
        assert!(c.buffer.0 <= 8192 && c.buffer.1 <= 8192);
    }
}

#[cfg(test)]
mod mouse_history_tests {
    use super::{keyboard_history_direction, mouse_history_direction};
    #[test]
    fn keyboard_browser_navigation_aliases() {
        assert_eq!(keyboard_history_direction(158, false), Some(false));
        assert_eq!(keyboard_history_direction(159, false), Some(true));
        assert_eq!(keyboard_history_direction(105, true), Some(false));
        assert_eq!(keyboard_history_direction(106, true), Some(true));
        assert_eq!(keyboard_history_direction(105, false), None);
        assert_eq!(keyboard_history_direction(106, false), None);
    }
    #[test]
    fn evdev_side_buttons_map_to_browser_history() {
        for b in [0x113, 0x116] {
            assert_eq!(mouse_history_direction(b), Some(false));
        }
        for b in [0x114, 0x115] {
            assert_eq!(mouse_history_direction(b), Some(true));
        }
        for b in [0x110, 0x111, 0x112, 0x117] {
            assert_eq!(mouse_history_direction(b), None);
        }
    }
}
