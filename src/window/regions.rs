//! Keep input and background-effect regions in logical surface coordinates.
use super::Preview;
#[cfg(feature = "lab")]
use super::WindowRole;
use super::content::Content;
use super::host::Host;
#[cfg(feature = "lab")]
use super::lab;
use wayland_client::QueueHandle;
use wayland_client::protocol::wl_region;
use wayland_protocols::ext::background_effect::v1::client::ext_background_effect_surface_v1 as bg_surface;

type Rectangles = Vec<[i32; 4]>;
#[derive(Default)]
pub(super) struct Regions {
    effect: Option<bg_surface::ExtBackgroundEffectSurfaceV1>,
    blur_size: Option<[u32; 2]>,
    banner: Option<(Rectangles, Rectangles)>,
}
impl Regions {
    pub(super) fn destroy(self) {
        if let Some(effect) = self.effect {
            effect.destroy();
        }
    }
}
impl Host {
    pub(super) fn has_effect(&self) -> bool {
        self.regions.effect.is_some()
    }

    fn set_region(
        &self,
        qh: &QueueHandle<Preview>,
        rects: &[[i32; 4]],
        apply: impl FnOnce(&wl_region::WlRegion),
    ) {
        let region = self.compositor.create_region(qh, ());
        for &[x, y, w, h] in rects {
            region.add(x, y, w, h);
        }
        apply(&region);
        region.destroy();
    }

    fn sync_effect(&mut self, state: &Preview, qh: &QueueHandle<Preview>) {
        let use_effect = state.blur_supported && !self.has_effect();
        // The optical lab leaves the blur region unset to allow refraction.
        #[cfg(feature = "lab")]
        let use_effect = use_effect
            && !matches!(
                state.spec.role,
                WindowRole::Lab(lab::Mode::Lens { optical: true, .. })
            );
        if use_effect {
            self.regions.effect = self
                .bg_manager
                .as_ref()
                .map(|m| m.get_background_effect(&state.surface, qh, ()));
            self.regions.blur_size = None;
            self.regions.banner = None;
        }
        if !state.blur_supported {
            if let Some(effect) = self.regions.effect.take() {
                effect.destroy();
            }
            self.regions.blur_size = None;
        }
    }
    pub(super) fn sync_geometry(&mut self, state: &Preview, qh: &QueueHandle<Preview>) {
        self.sync_effect(state, qh);
        let surface = &state.surface;
        match &state.content {
            Content::Notification(n) => {
                let next = (n.regions(false), n.regions(true));
                if self.regions.banner.as_ref() != Some(&next) {
                    self.set_region(qh, &next.0, |r| surface.set_input_region(Some(r)));
                    if let Some(e) = &self.regions.effect {
                        self.set_region(qh, &next.1, |r| e.set_blur_region(Some(r)));
                    }
                    self.regions.banner = Some(next);
                }
            }
            _ if self.regions.blur_size == Some(state.size) => {}
            Content::Settings(_) => {
                let window = crate::settings::window_regions(state.size);
                self.set_region(qh, &window, |r| surface.set_input_region(Some(r)));
                surface.set_opaque_region(None);
                if let Some(e) = &self.regions.effect {
                    let sidebar = crate::settings::sidebar_blur_regions(state.size, &window);
                    self.set_region(qh, &sidebar, |r| e.set_blur_region(Some(r)));
                }
                self.regions.blur_size = Some(state.size);
            }
            #[cfg(feature = "lab")]
            Content::Lab(_) => {
                if let WindowRole::Lab(mode) = state.spec.role {
                    let region = self.compositor.create_region(qh, ());
                    mode.regions(
                        state.size,
                        surface,
                        &region,
                        self.regions.effect.as_ref(),
                        &self.compositor,
                        qh,
                    );
                    region.destroy();
                    self.regions.blur_size = Some(state.size);
                }
            }
        }
        self.viewport
            .set_destination(state.size[0] as i32, state.size[1] as i32);
        if let Some(xdg) = self.xdg.as_ref() {
            xdg.set_window_geometry(0, 0, state.size[0] as i32, state.size[1] as i32);
        }
    }
}
