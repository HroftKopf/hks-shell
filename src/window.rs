//! Window layout contracts and the standalone xdg-toplevel host.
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

// Standalone xdg-shell preview. Owns its connection and GPU surface; never
// participates in launcher IPC and never changes launcher state.
use crate::renderer::{groups::GroupRenderer, scale::RenderContext};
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
    #[cfg(feature = "lab")]
    lab: Option<lab::State>,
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
        #[cfg(feature = "lab")]
        if let Some(lab) = &mut self.lab {
            self.dirty |= lab.hover(p, self.size, self.cursor.as_ref(), self.pointer_serial);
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
                if let Some(pointer) = s.pointer.take()
                    && pointer.version() >= 3
                {
                    pointer.release();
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
            } if s.pointer_position.is_some() => s.hover(Some([surface_x, surface_y])),
            wl_pointer::Event::Leave { surface, .. } if surface == s.surface => s.hover(None),
            wl_pointer::Event::Axis {
                axis: WEnum::Value(wl_pointer::Axis::VerticalScroll),
                value,
                ..
            } => {
                if let (Some(settings), Some(pos)) = (s.settings.as_mut(), s.pointer_position)
                    && settings.scroll_sidebar(s.size, pos, value as f32)
                {
                    s.dirty = true;
                }
                s.hover(s.pointer_position);
            }
            wl_pointer::Event::Button {
                button: 0x110,
                state: WEnum::Value(wl_pointer::ButtonState::Pressed),
                #[cfg(feature = "lab")]
                serial,
                ..
            } => {
                #[cfg(feature = "lab")]
                if let Some(lab) = &mut s.lab {
                    lab.press(s.pointer_position, s.size, serial);
                    s.dirty = true;
                    s.hover(s.pointer_position);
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
                #[cfg(feature = "lab")]
                if let Some(lab) = &mut s.lab {
                    lab.release();
                    s.hover(s.pointer_position);
                }
                if let Some(settings) = s.settings.as_mut() {
                    s.dirty |= settings.release();
                }
            }
            wl_pointer::Event::Button {
                button,
                state: WEnum::Value(wl_pointer::ButtonState::Pressed),
                #[cfg(feature = "lab")]
                serial,
                ..
            } => {
                #[cfg(feature = "lab")]
                if let Some(lab) = &mut s.lab {
                    s.closed |= lab.button(button, serial);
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
                    s.dirty |= settings.close_menus();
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
                    if settings.menu_key(s.size, key) {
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
                }
                #[cfg(feature = "lab")]
                if let Some(lab) = &mut s.lab {
                    s.dirty |= lab.key(key, s.size);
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
                if let Some(m) = s.monitors.remove(&name)
                    && m.proxy.version() >= 3
                {
                    m.proxy.release();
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
            #[cfg(feature = "lab")]
            if let Some(lab) = &mut s.lab {
                lab.constrain(s.size);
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
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = e
            && scale > 0
        {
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

fn gpu_startup_error(error: impl std::fmt::Display) -> ! {
    eprintln!("hks-shell: GPU initialization failed: {error}. Check the Vulkan driver.");
    std::process::exit(1)
}

pub fn run_settings() {
    log::debug!("event=settings_open");
    run_window(WindowSpec::settings(), None);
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
        run_window(
            WindowSpec {
                role: WindowRole::Notification,
                initial: view.size(),
                minimum: [1, 1],
                resizable: false,
            },
            Some(view),
        );
    }
}
fn run_window(spec: WindowSpec, notification: Option<crate::notifications::View>) {
    let banner = notification.is_some();
    let settings = spec.role == WindowRole::SettingsToplevel;
    #[cfg(feature = "lab")]
    let interactive = spec.role != WindowRole::Lab(lab::Mode::Preview);
    #[cfg(not(feature = "lab"))]
    let interactive = true;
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
    let cursor_manager: Option<WpCursorShapeManagerV1> = if interactive {
        globals.bind(&qh, 1..=1, ()).ok()
    } else {
        None
    };
    let _seat: Option<wl_seat::WlSeat> = if interactive {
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
        #[cfg(feature = "lab")]
        lab: match spec.role {
            WindowRole::Lab(mode) => Some(lab::State::new(mode, _seat.clone(), top.clone())),
            _ => None,
        },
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
        instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
            raw_display_handle: Some(raw_display),
            raw_window_handle: raw_window,
        })
    };
    let gpu_surface = match gpu_surface {
        Ok(surface) => surface,
        Err(error) => gpu_startup_error(error),
    };
    let adapter = match pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::LowPower,
        compatible_surface: Some(&gpu_surface),
        force_fallback_adapter: false,
        apply_limit_buckets: false,
    })) {
        Ok(adapter) => adapter,
        Err(error) => gpu_startup_error(error),
    };
    // Downlevel defaults cap 2D textures below common desktop resolutions.
    // Request the adapter's actual 2D limit while retaining other defaults.
    let mut limits = wgpu::Limits::downlevel_defaults();
    limits.max_texture_dimension_2d = adapter.limits().max_texture_dimension_2d;
    let (device, queue) =
        match pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some(match spec.role {
                WindowRole::SettingsToplevel => "settings window",
                WindowRole::Notification => "notification window",
                #[cfg(feature = "lab")]
                WindowRole::Lab(_) => "scene preview",
            }),
            required_features: wgpu::Features::empty(),
            required_limits: limits,
            experimental_features: Default::default(),
            memory_hints: crate::renderer::memory_hints(),
            trace: wgpu::Trace::Off,
        })) {
            Ok(device) => device,
            Err(error) => gpu_startup_error(error),
        };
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
        .or_else(|| caps.formats.first().copied())
        .unwrap_or_else(|| gpu_startup_error("no supported surface formats"));
    // liquid-rust requires linear-colour sampling and an sRGB or float target.
    #[cfg(all(feature = "lab", hks_liquid_rust_lab))]
    let format = if spec.role == WindowRole::Lab(lab::Mode::Scene) {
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
        .unwrap_or_else(|| gpu_startup_error("unsupported surface configuration"));
    config.format = format;
    config.alpha_mode = caps
        .alpha_modes
        .iter()
        .copied()
        .find(|m| *m == wgpu::CompositeAlphaMode::PreMultiplied)
        .or_else(|| caps.alpha_modes.first().copied())
        .unwrap_or_else(|| gpu_startup_error("no supported surface alpha modes"));
    if banner {
        eprintln!(
            "[notifications] surface alpha mode {:?}; available {:?}",
            config.alpha_mode, caps.alpha_modes
        );
        surface.set_opaque_region(None);
    }
    #[cfg(feature = "lab")]
    if state.lab.is_some() && interactive {
        surface.set_opaque_region(None);
        eprintln!("[glass-lab] drag with left mouse button; Esc or right click closes");
    }
    config.present_mode = wgpu::PresentMode::Fifo;
    let mut renderer = GroupRenderer::new(&device, &queue, format);
    #[cfg(all(feature = "lab", hks_liquid_rust_lab))]
    let mut liquid_lab = (spec.role == WindowRole::Lab(lab::Mode::Scene)).then(|| {
        eprintln!(
            "[glass-lab] liquid-rust 0.2.6; strong refraction=1.0 depth=40 frost=1.8; continuous corners and SSAA 2x2 (if supported). Keys 1/2/3: strength; Space: bypass"
        );
        crate::liquid_lab::LiquidLab::new(&device, format)
    });
    let mut effect = None;
    let mut blur_size = None;
    let mut banner_regions = None;
    let mut applied = None;
    #[cfg(feature = "lab")]
    let intro = crate::animation::Track::new(
        0.0,
        1.0,
        std::time::Instant::now(),
        std::time::Duration::from_millis(220),
    );
    let idle_poll_ns = 100_000_000;
    #[cfg(feature = "lab")]
    let idle_poll_ns = if spec.role == WindowRole::Lab(lab::Mode::Scene) {
        16_000_000
    } else {
        idle_poll_ns
    };
    while !state.closed {
        let mut scrolled = false;
        if let Some(s) = state.settings.as_mut() {
            state.dirty |= s.poll_sound();
            state.dirty |= s.poll_toggles();
            state.dirty |= s.poll_system_theme();
            state.dirty |= s.poll_glass();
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
            if previous != n.position()
                && let Some(layer) = state.layer.as_ref()
            {
                layer.set_anchor(notification_anchor(n.position()));
                layer.commit();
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
        let (opacity, settled) = match state.notification.as_ref() {
            Some(n) => n.opacity(),
            #[cfg(feature = "lab")]
            None if spec.role == WindowRole::Lab(lab::Mode::Preview) => {
                intro.sample(std::time::Instant::now())
            }
            None => (1.0, true),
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
                    "window: logical={}x{}, buffer={}x{}, output_scale={:.3}, raster_scale={:.3}, GPU limit={limit}",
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
            let use_effect = state.blur_supported && effect.is_none();
            // The optical lab leaves the blur region unset to allow refraction.
            #[cfg(feature = "lab")]
            let use_effect = use_effect
                && !matches!(
                    spec.role,
                    WindowRole::Lab(lab::Mode::Lens { optical: true, .. })
                );
            if use_effect {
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
                let region = compositor.create_region(&qh, ());
                if settings {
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
                }
                #[cfg(feature = "lab")]
                if let WindowRole::Lab(mode) = spec.role {
                    mode.regions(
                        state.size,
                        &surface,
                        &region,
                        effect.as_ref(),
                        &compositor,
                        &qh,
                    );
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
                    let mut scene = match spec.role {
                        WindowRole::Notification => {
                            let n = state.notification.as_ref().expect("notification view");
                            n.scene(effect.is_some() && n.wants_blur())
                        }
                        WindowRole::SettingsToplevel => {
                            state.settings.as_ref().expect("settings").scene(state.size)
                        }
                        #[cfg(feature = "lab")]
                        WindowRole::Lab(_) => state.lab.as_ref().expect("lab").scene(state.size),
                    };
                    scene.transform.opacity = opacity;
                    #[cfg(all(feature = "lab", hks_liquid_rust_lab))]
                    if let Some(lab) = liquid_lab.as_mut() {
                        let lens = state.lab.as_ref().expect("scene lab");
                        lens.update_footer(&mut scene, state.size);
                        lab.encode(
                            &device,
                            &queue,
                            &mut encoder,
                            &view,
                            &mut renderer,
                            &scene,
                            context,
                            lens.pos,
                            lens.bypass,
                            lens.refraction,
                        );
                    } else {
                        renderer.encode(&device, &queue, &mut encoder, &view, &scene, context);
                    }
                    #[cfg(not(all(feature = "lab", hks_liquid_rust_lab)))]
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
                || s.glass_pending()
                || s.theme_animating()
        });
        let poll_window = state.dirty || audio_active || banner;
        #[cfg(feature = "lab")]
        let poll_window = poll_window || spec.role == WindowRole::Lab(lab::Mode::Scene);
        if poll_window {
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
                    } else if state
                        .settings
                        .as_ref()
                        .is_some_and(|s| s.notification_active() || s.displays_active())
                    {
                        250_000_000
                    } else {
                        idle_poll_ns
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
    if let Some(settings) = state.settings.as_mut() {
        settings.finish_glass();
    }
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
