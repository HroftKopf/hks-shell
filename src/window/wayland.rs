//! Registry, output tracking, scale and shell configure callbacks.
#[cfg(feature = "lab")]
use super::content::Content;
use super::{Monitor, Preview};
use smithay_client_toolkit::delegate_layer;
use smithay_client_toolkit::shell::wlr_layer::{
    LayerShellHandler, LayerSurface, LayerSurfaceConfigure,
};
use wayland_client::Proxy;
use wayland_client::globals::GlobalListContents;
use wayland_client::protocol::{wl_compositor, wl_output, wl_region, wl_registry, wl_surface};
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::ext::background_effect::v1::client::{
    ext_background_effect_manager_v1 as bg, ext_background_effect_surface_v1 as bg_surface,
};
use wayland_protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1, wp_fractional_scale_v1,
};
use wayland_protocols::wp::viewporter::client::{wp_viewport, wp_viewporter};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

impl Preview {
    pub(super) fn bind_monitor(
        &mut self,
        registry: &wl_registry::WlRegistry,
        name: u32,
        version: u32,
        qh: &QueueHandle<Self>,
    ) {
        if self.content.settings().is_none() || self.monitors.contains_key(&name) {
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
        if let Some(settings) = self.content.settings_mut() {
            self.dirty |= settings.set_wallpaper_output(size);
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
            if let Content::Lab(lab) = &mut s.content {
                lab.constrain(s.size);
            }
            s.configured = true;
            if s.content.settings().is_some() {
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
            if s.content.settings().is_some() {
                log::debug!(
                    "event=settings_scale raw={scale} output_scale={:.3}",
                    s.scale
                );
            }
        }
    }
}
