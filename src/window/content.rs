//! Each window owns exactly one view. The request supplies the initial
//! geometry before the compositor has assigned a surface role.
use super::WindowRole;
#[cfg(feature = "lab")]
use super::lab;
use super::{Preview, WindowSpec, notification_anchor};
use smithay_client_toolkit::shell::WaylandSurface;

pub(super) enum Request {
    Settings,
    Notification(Box<crate::notifications::View>),
    #[cfg(feature = "lab")]
    Lab(lab::Mode),
}
impl Request {
    pub(super) fn spec(&self) -> WindowSpec {
        match self {
            Self::Settings => WindowSpec::settings(),
            Self::Notification(view) => WindowSpec {
                role: WindowRole::Notification,
                initial: view.size(),
                minimum: [1, 1],
                resizable: false,
            },

            #[cfg(feature = "lab")]
            Self::Lab(mode) => mode.spec(),
        }
    }
}

pub(super) enum Content {
    Settings(Box<crate::settings::Settings>),
    Notification(Box<crate::notifications::View>),
    #[cfg(feature = "lab")]
    Lab(Box<lab::State>),
}
impl Content {
    pub(super) fn settings(&self) -> Option<&crate::settings::Settings> {
        if let Self::Settings(s) = self {
            Some(s)
        } else {
            None
        }
    }
    pub(super) fn settings_mut(&mut self) -> Option<&mut crate::settings::Settings> {
        if let Self::Settings(s) = self {
            Some(s)
        } else {
            None
        }
    }
    pub(super) fn scene(
        &self,
        size: [u32; 2],
        effect: bool,
    ) -> crate::renderer::hierarchy::LayerNode {
        match self {
            Self::Settings(s) => s.scene(size),
            Self::Notification(n) => n.scene(effect && n.wants_blur()),
            #[cfg(feature = "lab")]
            Self::Lab(lab) => lab.scene(size),
        }
    }
}
impl Preview {
    pub(super) fn poll_content(&mut self) {
        match &mut self.content {
            Content::Settings(s) => {
                self.dirty |= s.poll_config_opener();
                self.dirty |= s.poll_sound();
                self.dirty |= s.poll_toggles();
                self.dirty |= s.poll_system_theme();
                self.dirty |= s.poll_glass();
                self.dirty |= s.poll_theme_animation();
                self.dirty |= s.poll_notifications();
                self.dirty |= s.poll_displays();
                self.dirty |= s.poll_wallpaper();

                if s.poll_scroll(self.size) {
                    self.dirty = true;
                    self.hover(self.pointer_position);
                }
            }
            Content::Notification(n) => {
                let previous = n.position().to_owned();
                self.dirty |= n.poll();
                if n.finished() {
                    self.closed = true;
                    return;
                }
                if previous != n.position()
                    && let Some(layer) = self.layer.as_ref()
                {
                    layer.set_anchor(notification_anchor(n.position()));
                    layer.commit();
                }
                let size = n.size();
                if size != self.size {
                    self.size = size;
                    self.dirty = true;
                    if let Some(layer) = self.layer.as_ref() {
                        layer.set_size(size[0], size[1]);
                        layer.commit();
                    }
                }
            }
            #[cfg(feature = "lab")]
            Content::Lab(_) => {}
        }
    }
    pub(super) fn opacity(
        &self,
        #[cfg(feature = "lab")] intro: &crate::animation::Track,
    ) -> (f32, bool) {
        match &self.content {
            Content::Notification(n) => n.opacity(),
            #[cfg(feature = "lab")]
            Content::Lab(_) if self.spec.role == WindowRole::Lab(lab::Mode::Preview) => {
                intro.sample(std::time::Instant::now())
            }
            _ => (1.0, true),
        }
    }
}
