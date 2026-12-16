//! Seat capabilities, cursor updates, pointer and keyboard dispatch.
use super::Preview;
use super::content::Content;
use wayland_client::Proxy;
use wayland_client::protocol::{wl_keyboard, wl_pointer, wl_seat};
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::{
    Shape, WpCursorShapeDeviceV1,
};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_manager_v1::WpCursorShapeManagerV1;

impl Preview {
    pub(super) fn hover(&mut self, p: Option<[f64; 2]>) {
        self.pointer_position = p;
        #[cfg(feature = "lab")]
        if let Content::Lab(lab) = &mut self.content {
            self.dirty |= lab.hover(p, self.size, self.cursor.as_ref(), self.pointer_serial);
        }
        if let Content::Notification(n) = &mut self.content {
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
        if let Some(s) = self.content.settings_mut() {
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
                if let Some(settings) = s.content.settings_mut() {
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
        qh: &QueueHandle<Self>,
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
                if let (Some(settings), Some(pos)) = (s.content.settings_mut(), s.pointer_position)
                    && settings.scroll_sidebar(s.size, pos, value as f32)
                {
                    s.dirty = true;
                }
                s.hover(s.pointer_position);
            }
            wl_pointer::Event::Button {
                button: 0x110,
                state: WEnum::Value(wl_pointer::ButtonState::Pressed),
                serial,
                ..
            } => {
                #[cfg(feature = "lab")]
                if let Content::Lab(lab) = &mut s.content {
                    lab.press(s.pointer_position, s.size, serial);
                    s.dirty = true;
                    s.hover(s.pointer_position);
                    return;
                }
                if let (Content::Notification(n), Some(pos)) = (&s.content, s.pointer_position)
                    && let Some(target) = n.click_target(pos)
                {
                    s.activation.click(target, serial, &s.surface, qh);
                }
                if let (Some(settings), Some(pos)) = (s.content.settings_mut(), s.pointer_position)
                {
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
                if let Content::Lab(lab) = &mut s.content {
                    lab.release();
                    s.hover(s.pointer_position);
                }
                if let Some(settings) = s.content.settings_mut() {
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
                if let Content::Lab(lab) = &mut s.content {
                    s.closed |= lab.button(button, serial);
                    return;
                }
                // wl_pointer delivers button events for the focused surface;
                // do not depend on a cached motion coordinate to navigate.
                if let Some(settings) = s.content.settings_mut() {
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
                if let Some(settings) = s.content.settings_mut() {
                    s.dirty |= settings.unfocus_search();
                    s.dirty |= settings.close_menus();
                }
            }
            wl_keyboard::Event::Key {
                key,
                state: WEnum::Value(wl_keyboard::KeyState::Pressed),
                ..
            } => {
                if let Some(settings) = s.content.settings_mut() {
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
                if let Content::Lab(lab) = &mut s.content {
                    s.dirty |= lab.key(key, s.size);
                }
            }
            _ => {}
        }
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
