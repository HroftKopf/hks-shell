//! Device selection, launcher pipelines and first-frame warmup.

use super::glass::Uniforms;
use super::resources::CurveCache;
use super::scale::RenderContext;
use super::scene::Presentation;
use super::theme::Palette;
use super::{
    CHIP_GAP, CHIP_LEFT, GlyphBuffers, IconCache, RESULT_LEFT, RESULTS_TOP, REVEAL_IDLE, Renderer,
    ResultRows, SurfaceConfig, composition, gpu_instance, gpu_profile, memory_hints, mode_selector,
    mode_symbols, physical,
};
use glyphon::{Cache as GlyphonCache, FontSystem, SwashCache, TextAtlas, TextRenderer, Viewport};
use std::cell::RefCell;
use std::rc::Rc;
use wayland_client::{Connection, protocol::wl_surface::WlSurface};

fn glass_pipeline(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    format: wgpu::TextureFormat,
    uniforms: &Uniforms,
) -> (wgpu::RenderPipeline, wgpu::Buffer, wgpu::BindGroup) {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("glass shader"),
        source: wgpu::ShaderSource::Wgsl(include_str!("../../assets/shaders/glass.wgsl").into()),
    });

    let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("glass uniforms"),
        size: std::mem::size_of::<Uniforms>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&uniform_buffer, 0, bytemuck::bytes_of(uniforms));

    let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("glass bind group layout"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }],
    });

    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("glass bind group"),
        layout: &bind_group_layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform_buffer.as_entire_binding(),
        }],
    });

    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("glass pipeline layout"),
        bind_group_layouts: &[Some(&bind_group_layout)],
        immediate_size: 0,
    });

    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("glass pipeline"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            buffers: &[],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    });

    (pipeline, uniform_buffer, bind_group)
}

impl Renderer {
    pub fn new(
        connection: &Connection,
        surface: &WlSurface,
        config: SurfaceConfig,
        icon_cache: Rc<RefCell<IconCache>>,
    ) -> Result<Self, String> {
        Self::initialize(connection, surface, config, icon_cache, true)
    }

    pub fn prewarm(
        connection: &Connection,
        surface: &WlSurface,
        config: SurfaceConfig,
        icon_cache: Rc<RefCell<IconCache>>,
    ) -> Result<Self, String> {
        Self::initialize(connection, surface, config, icon_cache, false)
    }

    /// Some drivers defer compilation until the first draw. Submit the real
    /// compact scene once, without configuring, acquiring or presenting a surface.
    /// The first UI frame will use the same pipelines and glyph atlas.
    pub fn warm_first_frame(&mut self, placeholder: &str) {
        debug_assert!(self.surface.is_none());
        let target = composition::ColorTarget::new(
            &self.device,
            self.config.format,
            (self.config.width, self.config.height),
            "launcher warmup",
        );
        // Match the empty All-mode refresh, including buffers with no rows.
        // This also resolves their font faces before the first hotkey.
        self.set_chip("", 0.0);
        self.set_text(placeholder, true, 0);
        self.set_ghost("");
        self.set_hints(&[], &[]);
        self.set_answer(None);
        self.set_calc_expr(None);
        self.set_results(ResultRows::default());
        // Exercise the transition pass as well as the content underneath.
        self.set_transition([1.0, 1.0, 0.5, 0.0]);
        self.draw_to(target.view);
        self.set_transition([1.0, 1.0, 1.0, 0.0]);
        self.root_effect.release();
        self.cleanup_pending = true;
        if crate::perf::scripted() {
            // Charge the complete GPU warmup to the reported startup time.
            // A regular daemon never waits here and can handle IPC immediately.
            self.device
                .poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: Some(std::time::Duration::from_secs(30)),
                })
                .expect("profile warmup did not finish");
            self.cleanup_pending = false;
        }
    }

    fn initialize(
        connection: &Connection,
        surface: &WlSurface,
        config: SurfaceConfig,
        icon_cache: Rc<RefCell<IconCache>>,
        attach: bool,
    ) -> Result<Self, String> {
        let SurfaceConfig {
            size: (width, height),
            scale: render_scale,
            params,
            continuous,
            canvas_height,
        } = config;
        let instance = gpu_instance();

        let surface = Self::create_surface(&instance, connection, surface)
            .map_err(|error| format!("cannot create Wayland GPU surface: {error}"))?;

        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .map_err(|error| format!("no suitable GPU adapter (check Vulkan driver): {error}"))?;

        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("hks-shell device"),
            required_features: gpu_profile::GpuProfile::features(&adapter),
            required_limits: wgpu::Limits {
                max_texture_dimension_2d: adapter.limits().max_texture_dimension_2d,
                ..wgpu::Limits::downlevel_defaults()
            },
            experimental_features: wgpu::ExperimentalFeatures::default(),
            memory_hints: memory_hints(),
            trace: wgpu::Trace::Off,
        }))
        .map_err(|error| format!("cannot initialize GPU device: {error}"))?;

        let caps = surface.get_capabilities(&adapter);
        // Prefer a plain (non-sRGB) UNORM format so shader colors map directly.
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
            .ok_or("GPU surface has no supported formats")?;
        // Prefer premultiplied alpha for the translucent surface.
        let alpha_mode = caps
            .alpha_modes
            .iter()
            .copied()
            .find(|m| *m == wgpu::CompositeAlphaMode::PreMultiplied)
            .or_else(|| caps.alpha_modes.first().copied())
            .ok_or("GPU surface has no supported alpha modes")?;

        let context = RenderContext::new(width, height, render_scale, render_scale);
        let panel_px = context.buffer;
        let pad_px = physical(crate::geometry::SHADOW_PAD as u32, render_scale);
        let canvas_height = canvas_height.map(|h| h.max(height));
        let backing = RenderContext::new(
            width,
            canvas_height.unwrap_or(height),
            render_scale,
            render_scale,
        );
        let mut config = surface
            .get_default_config(
                &adapter,
                backing.buffer.0 + 2 * pad_px,
                backing.buffer.1 + 2 * pad_px,
            )
            .ok_or("surface not supported by adapter")?;
        config.usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
        config.format = format;
        config.alpha_mode = alpha_mode;
        config.present_mode = wgpu::PresentMode::Fifo;
        if attach {
            crate::perf::surface_event("configure_new");
            let _swap = crate::perf::span(crate::perf::Stage::Swapchain);
            surface.configure(&device, &config);
        }

        // Text rendering setup (glyphon). Bundle Inter so the shell looks the
        // same regardless of what fonts the system has installed.
        let mut font_system = FontSystem::new();
        font_system
            .db_mut()
            .load_font_data(include_bytes!("../../assets/fonts/Inter-Bold.ttf").to_vec());
        let swash_cache = SwashCache::new();
        let glyphon_cache = GlyphonCache::new(&device);
        let viewport = Viewport::new(&device, &glyphon_cache);
        // The glass shader writes display-encoded RGB into a plain UNORM
        // target. Match that convention instead of converting glyph colors
        // to linear RGB a second time. An sRGB fallback target needs Accurate.
        let color_mode = if format.is_srgb() {
            glyphon::ColorMode::Accurate
        } else {
            glyphon::ColorMode::Web
        };
        let mut text_atlas =
            TextAtlas::with_color_mode(&device, &queue, &glyphon_cache, format, color_mode);
        let text_renderer = TextRenderer::new(
            &mut text_atlas,
            &device,
            wgpu::MultisampleState::default(),
            None,
        );
        let result_renderer = TextRenderer::new(
            &mut text_atlas,
            &device,
            wgpu::MultisampleState::default(),
            None,
        );
        let buffers = GlyphBuffers::new(&mut font_system, width, height);
        let text_color = Palette::color(params.palette.symbol, 255);

        let curve = crate::geometry::Curve::for_height(
            params.corner_transition,
            params.radius,
            height as f32,
        );
        let mut inner_curves = CurveCache::default();

        let uniforms = Uniforms::initial(
            &params,
            context,
            &curve,
            continuous,
            pad_px,
            &mut inner_curves,
        );
        let (pipeline, uniform_buffer, bind_group) =
            glass_pipeline(&device, &queue, format, &uniforms);
        let mode_symbols = mode_symbols::ModeSymbols::new(&device, &queue, format);
        let root_effect = composition::RootEffect::new(&device, format);
        let result_effect = composition::RootEffect::new_overlay(&device, format);
        let gpu_profile = gpu_profile::GpuProfile::new(&device, &queue);
        let mut renderer = Self {
            surface: if attach { Some(surface) } else { None },
            instance,
            adapter,
            device,
            queue,
            config,
            pipeline,
            mode_symbols,
            root_effect,
            result_effect,
            gpu_profile,
            cleanup_pending: false,
            transition_pose: [1.0, 1.0, 1.0, 0.0],
            uniform_buffer,
            uniforms_dirty: std::cell::Cell::new(canvas_height.is_some()),
            row_shape_key: None,
            hint_shape_key: None,
            input_shape_key: None,
            chip_shape_key: None,
            ghost_shape_key: None,
            answer_shape_key: None,
            expr_shape_key: None,
            glyphs_dirty: true,
            icon_names_key: None,
            bind_group,
            params,
            curve,
            curve_cache: CurveCache::default(),
            inner_curves: RefCell::new(inner_curves),
            continuous,
            panel_px,
            canvas_height,
            visual_height: canvas_height.map(|_| height as f32),
            context,
            pad_px,
            destination: None,
            geometry_tween: None,
            render_scale,
            sel_top: 0.0,
            sel_height: 0.0,
            row_count: 0.0,
            caret_base_x: CHIP_LEFT + 62.0 + CHIP_GAP,
            caret_offset: -0.9,
            input_scroll: 0.0,
            query_selection: None,
            results_left: RESULT_LEFT,
            sel_grow: 1.0,
            reveal_t: REVEAL_IDLE,
            presentation: Presentation::default(),
            separator_top: 0.0,
            hide_bar_divider: 0.0,
            sb_track_top: RESULTS_TOP + 1.0,
            copy_hover: 0.0,
            calc_grow: 0.0,
            hover_top: 0.0,
            answer_lines: 1,
            expr_lines: 1,
            selected: 0,
            n_rows: 0,
            icon_bases: Vec::new(),
            icon_rows: Vec::new(),
            own_icon_tiles: [[0; 4]; 2],
            caret_alpha: 1.0,
            scrollbar_top: 0.0,
            scrollbar_height: 0.0,
            scrollbar_hover: false,
            scroll_offset: 0.0,

            font_system,
            swash_cache,
            viewport,
            text_atlas,
            text_renderer,
            result_renderer,
            buffers,
            query_line_w: 0.0,
            text_color,
            mode_pos: 0.0,
            mode_stretch: 0.0,
            mode_merging: false,
            mode_hover: None,
            scope_icon_blend: mode_selector::ScopeIconBlend::default(),
            inline_hint_key: None,
            inline_hint_calculator: false,
            has_answer: false,
            has_calc_expr: false,
            chip_width: 0.0,
            chip_text_left: CHIP_LEFT * render_scale,
            input_left: CHIP_LEFT * render_scale,

            icon_cache,
        };
        renderer.rebuild_mode_glyphs();
        Ok(renderer)
    }
}
