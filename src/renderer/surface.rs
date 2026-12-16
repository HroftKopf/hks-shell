//! Wayland attachment, canvas sizing, acquisition and presentation.

use super::scale::RenderContext;
use super::scene::Presentation;
use super::{BAR_H, CHIP_LEFT, RenderOutcome, Renderer, SurfaceConfig, mode_selector, physical};
use raw_window_handle::{
    RawDisplayHandle, RawWindowHandle, WaylandDisplayHandle, WaylandWindowHandle,
};
use std::ptr::NonNull;
use wayland_client::{Connection, protocol::wl_surface::WlSurface};

/// A successful reconfiguration can supply this same frame. Give it one
/// immediate attempt before yielding to the event loop. Occlusion, timeouts
/// and a second Outdated must yield, even if the driver keeps reporting them.
fn acquire_with_retry(
    mut acquire: impl FnMut() -> Option<wgpu::CurrentSurfaceTexture>,
    reconfigure: impl FnOnce() -> bool,
) -> Option<wgpu::CurrentSurfaceTexture> {
    use wgpu::CurrentSurfaceTexture::*;
    match acquire()? {
        Outdated => {
            if !reconfigure() {
                return None;
            }
            let frame = acquire()?;
            if matches!(frame, Success(_) | Suboptimal(_)) {
                crate::perf::surface_event("outdated_recovered");
            }
            Some(frame)
        }
        frame => Some(frame),
    }
}

#[test]
fn outdated_retries_once_only_after_successful_reconfigure() {
    use wgpu::CurrentSurfaceTexture::*;
    let mut attempts = [Outdated, Outdated].into_iter();
    let mut configured = false;
    let result = acquire_with_retry(
        || attempts.next(),
        || {
            configured = true;
            true
        },
    );
    assert!(configured && matches!(result, Some(Outdated)));
    assert_eq!(attempts.len(), 0);

    let mut attempts = [Outdated, Timeout].into_iter();
    assert!(acquire_with_retry(|| attempts.next(), || false).is_none());
    assert_eq!(attempts.len(), 1);
}

#[test]
fn non_outdated_acquisitions_do_not_reconfigure() {
    use wgpu::CurrentSurfaceTexture::*;
    for frame in [Timeout, Occluded, Validation, Lost] {
        let mut frames = [frame].into_iter();
        assert!(
            acquire_with_retry(|| frames.next(), || panic!("unexpected reconfigure")).is_some()
        );
    }
    assert!(acquire_with_retry(|| None, || panic!("invalid surface")).is_none());
}

impl Renderer {
    /// The caller owns the connection and Wayland surface until detachment.
    pub(crate) fn create_surface(
        instance: &wgpu::Instance,
        connection: &Connection,
        surface: &WlSurface,
    ) -> Result<wgpu::Surface<'static>, wgpu::CreateSurfaceError> {
        use wayland_client::Proxy;
        let display_ptr = connection.backend().display_ptr().cast();
        let surface_ptr = surface.id().as_ptr().cast();
        let raw_display = RawDisplayHandle::Wayland(WaylandDisplayHandle::new(
            NonNull::new(display_ptr).expect("null wl_display pointer"),
        ));
        let raw_window = RawWindowHandle::Wayland(WaylandWindowHandle::new(
            NonNull::new(surface_ptr).expect("null wl_surface pointer"),
        ));

        // SAFETY: Both handles come directly from the live Wayland objects.
        // Ui drops the renderer before its layer surface and detaches it before
        // parking. Standalone windows drop Gpu before Host::close, and prewarm
        // releases the probe surface before returning to App.
        unsafe {
            instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                raw_display_handle: Some(raw_display),
                raw_window_handle: raw_window,
            })
        }
    }

    /// Change only raster density; preserve logical layout and animation state.
    pub fn set_canvas_height(&mut self, height: u32) {
        self.canvas_height = Some(height.max(self.context.logical.1));
        if self.visual_height.is_none() {
            self.visual_height = Some(self.context.logical.1 as f32);
        }
        self.configure_canvas();
        self.write_uniforms();
    }

    fn configure_canvas(&mut self) {
        let height = self.canvas_height.unwrap_or(self.context.logical.1);
        let canvas = RenderContext::new(
            self.context.logical.0,
            height,
            self.render_scale,
            self.render_scale,
        );
        let (w, h) = (
            canvas.buffer.0 + 2 * self.pad_px,
            canvas.buffer.1 + 2 * self.pad_px,
        );
        if (self.config.width, self.config.height) != (w, h) {
            self.config.width = w;
            self.config.height = h;
            if let Some(surface) = self.surface.as_ref() {
                crate::perf::surface_event("configure_canvas");
                let _swap = crate::perf::span(crate::perf::Stage::Swapchain);
                surface.configure(&self.device, &self.config);
            }
        }
    }

    pub fn set_visual_height(&mut self, height: f32) {
        if self.canvas_height.is_none() || !height.is_finite() {
            return;
        }
        let height = height.max(BAR_H).min(self.canvas_height.unwrap() as f32);
        if self.visual_height == Some(height) {
            return;
        }
        self.visual_height = Some(height);
        self.glyphs_dirty = true; // the rounded content clip follows the visible height
        self.rebuild_panel_curve();
        self.write_uniforms();
    }

    pub fn set_render_scale(&mut self, scale: f32) -> bool {
        if !scale.is_finite() || scale <= 0.0 || scale == self.render_scale {
            return false;
        }
        let (w, h) = self.context.logical;
        let next = RenderContext::new(w, h, scale, scale);
        let pad = physical(crate::geometry::SHADOW_PAD as u32, scale);
        let limit = self.device.limits().max_texture_dimension_2d;
        let Some(width) = next.buffer.0.checked_add(pad.saturating_mul(2)) else {
            return false;
        };
        let canvas = RenderContext::new(w, self.canvas_height.unwrap_or(h), scale, scale);
        let Some(height) = canvas.buffer.1.checked_add(pad.saturating_mul(2)) else {
            return false;
        };
        if width > limit || height > limit {
            return false;
        }
        let ratio = scale / self.render_scale;
        self.chip_text_left *= ratio;
        self.input_left *= ratio;
        self.glyphs_dirty = true;
        self.render_scale = scale;
        self.context = next;
        self.panel_px = next.buffer;
        self.pad_px = pad;
        self.config.width = width;
        self.config.height = height;
        if let Some(surface) = self.surface.as_ref() {
            crate::perf::surface_event("configure_scale");
            let _swap = crate::perf::span(crate::perf::Stage::Swapchain);
            surface.configure(&self.device, &self.config);
        }
        self.write_uniforms();
        true
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        let _resize = crate::perf::span(crate::perf::Stage::Resize);
        if width == 0 || height == 0 {
            return;
        }
        let next = self.context.resized(width, height);
        let (pw, ph) = next.buffer;
        // Skip the costly swapchain reconfigure + buffer reshape when the
        // design size is unchanged (e.g. every frame of the open stretch, which
        // only breathes the on-screen viewport, not the design-space buffer).
        if self.context == next {
            return;
        }
        let height_changed = self.context.logical.1 != height;
        let width_changed = self.context.logical.0 != width;
        self.glyphs_dirty = true;
        self.context = next;
        self.panel_px = (pw, ph);
        if height_changed
            && self.visual_height.is_none()
            && self.continuous
            && self.params.corner_transition > 0.0
        {
            self.rebuild_panel_curve();
        }
        self.configure_canvas();
        // Full-row buffers are sized by set_results/set_hints, never by the
        // animated surface height. Re-shape only when their logical width changes.
        if width_changed {
            self.row_shape_key = None;
            self.hint_shape_key = None;
            self.input_shape_key = None;
            self.chip_shape_key = None;
            self.buffers
                .text_buffer
                .set_size(Some(width as f32), Some(BAR_H));
            self.buffers
                .icon_anchor
                .set_size(Some(width as f32), Some(height as f32));
            self.rebuild_mode_glyphs();
        }
        self.write_uniforms();
    }

    /// Must run before the owner destroys the raw wl_surface.
    pub fn detach_surface(&mut self) {
        self.surface.take();
        self.root_effect.release();
        self.result_effect.release();
        self.cleanup_pending = true;
        self.destination = None;
    }

    /// Reuse GPU resources on a new Wayland surface. Reject incompatible
    /// adapters/formats instead of reusing pipelines with the wrong format.
    pub fn reattach_surface(
        &mut self,
        connection: &Connection,
        surface: &WlSurface,
        config: SurfaceConfig,
    ) -> bool {
        let SurfaceConfig {
            size: (width, height),
            scale,
            params,
            continuous,
            canvas_height,
        } = config;
        if self.surface.is_some() || !scale.is_finite() || scale <= 0.0 || width == 0 || height == 0
        {
            return false;
        }
        let Ok(surface) = Self::create_surface(&self.instance, connection, surface) else {
            return false;
        };
        let caps = surface.get_capabilities(&self.adapter);
        if !caps.formats.contains(&self.config.format)
            || !caps.alpha_modes.contains(&self.config.alpha_mode)
            || !caps.present_modes.contains(&wgpu::PresentMode::Fifo)
        {
            return false;
        }
        let context = RenderContext::new(width, height, scale, scale);
        let pad = physical(crate::geometry::SHADOW_PAD as u32, scale);
        let Some(w) = context.buffer.0.checked_add(pad.saturating_mul(2)) else {
            return false;
        };
        let canvas_height = canvas_height.map(|h| h.max(height));
        let backing = RenderContext::new(width, canvas_height.unwrap_or(height), scale, scale);
        let Some(h) = backing.buffer.1.checked_add(pad.saturating_mul(2)) else {
            return false;
        };
        let limit = self.device.limits().max_texture_dimension_2d;
        if w > limit || h > limit {
            return false;
        }
        // Reset all per-opening presentation; retain expensive font and GPU objects.
        let layout_changed = self.context.logical != context.logical;
        self.canvas_height = canvas_height;
        self.visual_height = canvas_height.map(|_| height as f32);
        self.params = params;
        self.continuous = continuous;
        self.geometry_tween = None;
        self.presentation = Presentation::default();
        self.transition_pose = [1.0, 1.0, 1.0, 0.0];
        self.context = context;
        self.panel_px = context.buffer;
        self.pad_px = pad;
        self.render_scale = scale;
        self.config.width = w;
        self.config.height = h;
        self.destination = None;
        // Shaping uses logical coordinates. A new surface or physical scale
        // requires fresh glyph placement, but the same text still has the
        // same layout. The setters check content and mode on every refresh.
        if layout_changed {
            self.row_shape_key = None;
            self.hint_shape_key = None;
            self.input_shape_key = None;
            self.chip_shape_key = None;
            self.ghost_shape_key = None;
            self.answer_shape_key = None;
            self.expr_shape_key = None;
        }
        self.icon_names_key = None;
        self.icon_bases.clear();
        self.icon_rows.clear();
        self.buffers.icon_glyphs.clear();
        self.own_icon_tiles = [[0; 4]; 2];
        self.glyphs_dirty = true;
        self.buffers
            .text_buffer
            .set_size(Some(width as f32), Some(height as f32));
        self.buffers
            .ghost_buffer
            .set_size(Some(width as f32), Some(height as f32));
        self.buffers
            .icon_anchor
            .set_size(Some(width as f32), Some(height as f32));
        self.buffers
            .chip_buffer
            .set_size(Some(width as f32), Some(height as f32));
        self.chip_width = 0.0;
        self.mode_pos = 0.0;
        self.mode_stretch = 0.0;
        self.mode_merging = false;
        self.mode_hover = None;
        self.scope_icon_blend = mode_selector::ScopeIconBlend::default();
        self.chip_text_left = CHIP_LEFT * scale;
        self.input_left = CHIP_LEFT * scale;
        self.input_scroll = 0.0;
        self.query_selection = None;
        self.query_line_w = 0.0;
        self.caret_offset = -0.9;
        self.inline_hint_key = None;
        self.inline_hint_calculator = false;
        self.copy_hover = 0.0;
        self.hover_top = 0.0;
        self.scrollbar_hover = false;
        self.rebuild_panel_curve();
        self.rebuild_mode_glyphs();
        self.write_uniforms();
        {
            crate::perf::surface_event("configure_reattach");
            let _swap = crate::perf::span(crate::perf::Stage::Swapchain);
            let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
            surface.configure(&self.device, &self.config);
            if let Some(error) = pollster::block_on(scope.pop()) {
                log::warn!("event=surface_validation_failed operation=reattach error={error:?}");
                return false;
            }
        }
        self.surface = Some(surface);
        self.cleanup_pending = false;
        true
    }

    /// Once the last submission completes, wgpu can retire its resources
    /// even if the launcher stays hidden. Never wait for the GPU on the UI thread.
    pub fn poll_parked(&mut self) {
        if self.cleanup_pending {
            self.cleanup_pending = self
                .device
                .poll(wgpu::PollType::Poll)
                .is_ok_and(|status| !status.is_queue_empty());
        }
        self.collect_gpu_profile();
    }

    pub fn collect_gpu_profile(&mut self) {
        if let Some(p) = self.gpu_profile.as_mut() {
            p.collect(&self.device);
        }
    }

    fn acquire(&self, surface: &wgpu::Surface<'_>) -> Option<wgpu::CurrentSurfaceTexture> {
        let _acquire = crate::perf::span(crate::perf::Stage::Acquire);
        // wgpu 30 may report validation via an error scope, or panic before
        // locating a configured device. Recover only the observed acquisition
        // panic; unrelated panics retain their original diagnostics.
        let acquired = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
            let frame = surface.get_current_texture();
            let error = pollster::block_on(scope.pop());
            (frame, error)
        }));
        let (frame, error) = match acquired {
            Ok(value) => value,
            Err(payload) => {
                let message = payload
                    .downcast_ref::<String>()
                    .map(String::as_str)
                    .or_else(|| payload.downcast_ref::<&str>().copied())
                    .unwrap_or("");
                if !message.contains("Surface is not configured for presentation") {
                    std::panic::resume_unwind(payload);
                }
                crate::perf::surface_event("unconfigured");
                log::warn!("event=surface_unconfigured operation=acquire");
                return None;
            }
        };
        if let Some(error) = error {
            crate::perf::surface_event("acquire_validation");
            log::warn!("event=surface_validation_failed operation=acquire error={error:?}");
            return None;
        }
        Some(frame)
    }

    pub(crate) fn render(
        &mut self,
        before_first_present: bool,
        before_present: impl FnOnce(),
    ) -> RenderOutcome {
        self.collect_gpu_profile();
        let Some(surface) = self.surface.as_ref() else {
            return RenderOutcome::SurfaceInvalid;
        };
        let Some(frame) = acquire_with_retry(
            || self.acquire(surface),
            || {
                crate::perf::surface_event("configure_outdated");
                if before_first_present {
                    crate::perf::surface_event("outdated_before_first_present");
                }
                let _swap = crate::perf::span(crate::perf::Stage::Swapchain);
                let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
                surface.configure(&self.device, &self.config);
                if let Some(error) = pollster::block_on(scope.pop()) {
                    log::warn!(
                        "event=surface_validation_failed operation=reconfigure error={error:?}"
                    );
                    return false;
                }
                true
            },
        ) else {
            return RenderOutcome::SurfaceInvalid;
        };
        let frame = match frame {
            wgpu::CurrentSurfaceTexture::Success(t)
            | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Outdated => {
                crate::perf::surface_event("outdated_deferred");
                return RenderOutcome::Retry;
            }
            wgpu::CurrentSurfaceTexture::Lost => {
                crate::perf::surface_event("lost");
                return RenderOutcome::SurfaceInvalid;
            }
            wgpu::CurrentSurfaceTexture::Timeout => {
                crate::perf::surface_event("retry_timeout");
                return RenderOutcome::Retry;
            }
            wgpu::CurrentSurfaceTexture::Occluded => {
                crate::perf::surface_event("retry_occluded");
                return RenderOutcome::Retry;
            }
            wgpu::CurrentSurfaceTexture::Validation => {
                crate::perf::surface_event("retry_validation");
                return RenderOutcome::Retry;
            }
        };

        {
            let _prepare = crate::perf::span(crate::perf::Stage::Prepare);
            if !self.draw_to(frame.texture.create_view(&Default::default())) {
                return RenderOutcome::Retry;
            }
        }
        {
            before_present();
            let _present = crate::perf::span(crate::perf::Stage::Present);
            self.queue.present(frame);
        }
        RenderOutcome::Presented
    }
}
