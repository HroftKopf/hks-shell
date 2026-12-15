//! GPU resources for the standalone Wayland windows.
#[cfg(feature = "lab")]
use super::lab;
use super::{Preview, WindowRole};
use crate::renderer::groups::GroupRenderer;
use crate::renderer::scale::RenderContext;
use wayland_client::Connection;

fn gpu_startup_error(error: impl std::fmt::Display) -> ! {
    log::error!(
        "event=window_gpu_init_failed error={:?} hint=check_vulkan_driver",
        error.to_string()
    );
    std::process::exit(1)
}

pub(super) struct Gpu {
    renderer: GroupRenderer,
    gpu_surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    applied: Option<(u32, u32)>,
    #[cfg(all(feature = "lab", hks_liquid_rust_lab))]
    liquid_lab: Option<crate::liquid_lab::LiquidLab>,
}
impl Gpu {
    pub(super) fn new(conn: &Connection, state: &Preview) -> Self {
        let spec = state.spec;
        let surface = &state.surface;
        let instance = crate::renderer::gpu_instance();
        let gpu_surface = crate::renderer::Renderer::create_surface(&instance, conn, surface);
        let gpu_surface = match gpu_surface {
            Ok(surface) => surface,
            Err(error) => gpu_startup_error(error),
        };
        let adapter =
            match pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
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
        if spec.role == WindowRole::Notification {
            log::debug!(
                "event=notification_surface alpha_mode={:?} available={:?}",
                config.alpha_mode,
                caps.alpha_modes
            );
            surface.set_opaque_region(None);
        }
        #[cfg(feature = "lab")]
        if matches!(spec.role, WindowRole::Lab(mode) if mode != lab::Mode::Preview) {
            surface.set_opaque_region(None);
            eprintln!("[glass-lab] drag with left mouse button; Esc or right click closes");
        }
        config.present_mode = wgpu::PresentMode::Fifo;
        let renderer = GroupRenderer::new(&device, &queue, format);
        #[cfg(all(feature = "lab", hks_liquid_rust_lab))]
        let liquid_lab = (spec.role == WindowRole::Lab(lab::Mode::Scene)).then(|| {
            eprintln!(concat!(
                "[glass-lab] liquid-rust 0.2.6; strong refraction=1.0 depth=40 frost=1.8; ",
                "continuous corners and SSAA 2x2 (if supported). ",
                "Keys 1/2/3: strength; Space: bypass"
            ));
            crate::liquid_lab::LiquidLab::new(&device, format)
        });

        Self {
            gpu_surface,
            device,
            queue,
            config,
            renderer,
            applied: None,
            #[cfg(all(feature = "lab", hks_liquid_rust_lab))]
            liquid_lab,
        }
    }
    pub(super) fn configure(&mut self, state: &Preview) -> RenderContext {
        let limit = self.device.limits().max_texture_dimension_2d;
        let raster_scale = preview_raster_scale(state.size, state.scale, limit);
        let context = RenderContext::new(state.size[0], state.size[1], state.scale, raster_scale);
        if self.applied != Some(context.buffer) {
            log::debug!(
                "event=window_configure logical={}x{} buffer={}x{} output_scale={:.3} raster_scale={:.3} gpu_limit={limit}",
                state.size[0],
                state.size[1],
                context.buffer.0,
                context.buffer.1,
                state.scale,
                raster_scale
            );

            self.config.width = context.buffer.0;
            self.config.height = context.buffer.1;
            self.gpu_surface.configure(&self.device, &self.config);
            self.applied = Some(context.buffer);
        }
        context
    }

    /// Keep a failed frame dirty so that the loop can retry it.
    pub(super) fn present(
        &mut self,
        state: &Preview,
        context: RenderContext,
        opacity: f32,
        effect: bool,
    ) -> bool {
        let Self {
            device,
            queue,
            renderer,
            gpu_surface,
            applied,
            #[cfg(all(feature = "lab", hks_liquid_rust_lab))]
            liquid_lab,
            ..
        } = self;
        match gpu_surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => {
                let view = frame.texture.create_view(&Default::default());
                let mut encoder = device.create_command_encoder(&Default::default());

                let mut scene = state.content.scene(state.size, effect);
                scene.transform.opacity = opacity;
                #[cfg(all(feature = "lab", hks_liquid_rust_lab))]
                if let Some(lab) = liquid_lab.as_mut() {
                    let super::Content::Lab(lens) = &state.content else {
                        unreachable!("scene lab")
                    };
                    lens.update_footer(&mut scene, state.size);
                    lab.encode(
                        device,
                        queue,
                        &mut encoder,
                        &view,
                        renderer,
                        &scene,
                        context,
                        lens.pos,
                        lens.bypass,
                        lens.refraction,
                    );
                } else {
                    renderer.encode(device, queue, &mut encoder, &view, &scene, context);
                }
                #[cfg(not(all(feature = "lab", hks_liquid_rust_lab)))]
                renderer.encode(device, queue, &mut encoder, &view, &scene, context);
                queue.submit(Some(encoder.finish()));
                queue.present(frame);
                renderer.finish_text();

                true
            }
            wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Outdated => {
                *applied = None;
                false
            }
            _ => {
                std::thread::sleep(std::time::Duration::from_millis(16));
                false
            }
        }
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
