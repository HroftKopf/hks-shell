//! Development-only windows and input. Omitted from both production editions.
use super::{Preview, WindowRole, WindowSpec};
use crate::renderer::{
    hierarchy::{Label, LayerNode, Rect, SceneIcon, Transform},
    layout::{horizontal_split, vertical_rows},
    panels::Panel,
};
use wayland_client::QueueHandle;
use wayland_client::protocol::{wl_compositor, wl_region, wl_seat, wl_surface};
use wayland_protocols::ext::background_effect::v1::client::ext_background_effect_surface_v1 as bg_surface;
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::{
    Shape, WpCursorShapeDeviceV1,
};
use wayland_protocols::xdg::shell::client::xdg_toplevel;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Preview,
    Scene,
    Lens { flat: bool, optical: bool },
}

pub(crate) fn run(flag: &str) {
    let mode = match flag {
        "--scene-preview" => Mode::Preview,
        "--glass-lab-scene" => Mode::Scene,
        "--glass-lab-flat" => Mode::Lens {
            flat: true,
            optical: false,
        },
        "--glass-lab" => Mode::Lens {
            flat: false,
            optical: apply_optics(),
        },
        _ => unreachable!("unrecognized lab flag"),
    };
    super::run_window(super::Request::Lab(mode));
}

fn apply_optics() -> bool {
    match crate::system_glass::apply_lab() {
        Ok(true) => {
            eprintln!(
                "[glass-lab] optical rule validated; blur=false, region=unset, real framebuffer refraction requested"
            );
            true
        }
        Ok(false) => {
            eprintln!(
                "[glass-lab] Desktop refraction unavailable. Check that HKS_NIRI_BIN matches the running niri-lg or Niri-glass build."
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
}

impl Mode {
    pub(super) fn spec(self) -> WindowSpec {
        let size = match self {
            Self::Preview => [900, 600],
            Self::Scene => LAB_SCENE_SIZE,
            Self::Lens { .. } => GLASS_LAB_SIZE,
        };
        WindowSpec {
            role: WindowRole::Lab(self),
            initial: size,
            minimum: if self == Self::Preview {
                [520, 320]
            } else {
                size
            },
            resizable: self == Self::Preview,
        }
    }

    pub(super) fn identity(self) -> (&'static str, &'static str) {
        match self {
            Self::Preview => ("hks-shell — Scene Preview", "hks-shell-scene-preview"),
            Self::Scene => ("hks-shell — Refraction Lab", "hks-shell-glass-lab-scene"),
            Self::Lens { flat, .. } => (
                "hks-shell — Glass Lab",
                if flat {
                    "hks-shell-glass-lab"
                } else {
                    "hks-shell-glass-lab-liquid"
                },
            ),
        }
    }
    pub(super) fn regions(
        self,
        [w, h]: [u32; 2],
        surface: &wl_surface::WlSurface,
        region: &wl_region::WlRegion,
        effect: Option<&bg_surface::ExtBackgroundEffectSurfaceV1>,
        compositor: &wl_compositor::WlCompositor,
        qh: &QueueHandle<Preview>,
    ) {
        match self {
            Self::Scene => {
                region.add(0, 0, w as i32, h as i32);
                surface.set_input_region(Some(region));
                surface.set_opaque_region(Some(region));
            }
            Self::Lens { .. } => {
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
                surface.set_input_region(Some(region));
                surface.set_opaque_region(None);
            }
            Self::Preview => {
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
                if let Some(e) = effect {
                    e.set_blur_region(Some(region));
                }
                return;
            }
        }
        if let Some(e) = effect {
            let empty = compositor.create_region(qh, ());
            e.set_blur_region(Some(&empty));
            empty.destroy();
        }
    }
}

pub(super) struct State {
    mode: Mode,
    pub(super) pos: [f32; 2],
    drag: Option<[f32; 2]>,
    pub(super) bypass: bool,
    #[cfg(hks_liquid_rust_lab)]
    pub(super) refraction: u8,
    seat: Option<wl_seat::WlSeat>,
    top: Option<xdg_toplevel::XdgToplevel>,
}
impl State {
    pub(super) fn new(
        mode: Mode,
        seat: Option<wl_seat::WlSeat>,
        top: Option<xdg_toplevel::XdgToplevel>,
    ) -> Self {
        Self {
            mode,
            pos: [310.0, 145.0],
            drag: None,
            bypass: false,
            seat,
            top,
            #[cfg(hks_liquid_rust_lab)]
            refraction: 3,
        }
    }

    pub(super) fn scene(&self, size: [u32; 2]) -> LayerNode {
        match self.mode {
            Mode::Preview => preview_scene(size),
            Mode::Scene => lab_test_scene(size, self.pos, self.bypass),
            Mode::Lens { flat, optical } => glass_lab_scene(size, flat, optical),
        }
    }

    pub(super) fn constrain(&mut self, size: [u32; 2]) {
        self.pos = clamp_lab_pos(size, self.pos);
    }

    pub(super) fn hover(
        &mut self,
        p: Option<[f64; 2]>,
        size: [u32; 2],
        cursor: Option<&WpCursorShapeDeviceV1>,
        serial: u32,
    ) -> bool {
        let Some(pos) = p else {
            self.release();
            return false;
        };
        if let Some(cursor) = cursor {
            cursor.set_shape(
                serial,
                if self.drag.is_some() {
                    Shape::Grabbing
                } else {
                    Shape::Grab
                },
            );
        }
        if let Some(grab) = self.drag {
            self.pos = clamp_lab_pos(size, [pos[0] as f32 - grab[0], pos[1] as f32 - grab[1]]);
            return true;
        }
        false
    }

    fn move_window(&self, serial: u32) {
        if let (Some(top), Some(seat)) = (&self.top, &self.seat) {
            top._move(seat, serial);
        }
    }

    pub(super) fn press(&mut self, pointer: Option<[f64; 2]>, size: [u32; 2], serial: u32) {
        if self.mode != Mode::Scene {
            self.move_window(serial);
            return;
        }
        if let Some(pos) = pointer {
            // Never hand the primary-button grab to the compositor in
            // the test scene. Even a click outside the subtle lens
            // centers it under the cursor and starts dragging.
            if !lab_contains(self.pos, pos) {
                self.pos = clamp_lab_pos(size, [pos[0] as f32 - 120.0, pos[1] as f32 - 48.0]);
            }
            self.drag = Some([pos[0] as f32 - self.pos[0], pos[1] as f32 - self.pos[1]]);
            if std::env::var_os("HKS_GLASS_LAB_DEBUG").is_some() {
                eprintln!("[glass-lab] press={pos:?} lens={:?}", self.pos);
            }
        }
    }
    pub(super) fn release(&mut self) {
        self.drag = None;
    }
    pub(super) fn button(&mut self, button: u32, serial: u32) -> bool {
        if button == 0x112 && self.mode == Mode::Scene {
            self.release();
            self.move_window(serial);
        }
        button == 0x111
    }
    pub(super) fn key(&mut self, key: u32, size: [u32; 2]) -> bool {
        if self.mode != Mode::Scene {
            return false;
        }
        if key == 57 {
            self.bypass = !self.bypass;
            return true;
        }
        #[cfg(hks_liquid_rust_lab)]
        if (2..=4).contains(&key) {
            self.refraction = (key - 1) as u8;
            self.bypass = false;
            return true;
        }
        let delta = match key {
            105 => [-12.0, 0.0],
            106 => [12.0, 0.0],
            103 => [0.0, -12.0],
            108 => [0.0, 12.0],
            _ => return false,
        };
        self.pos = clamp_lab_pos(size, [self.pos[0] + delta[0], self.pos[1] + delta[1]]);
        true
    }

    #[cfg(hks_liquid_rust_lab)]
    pub(super) fn update_footer(&self, scene: &mut LayerNode, size: [u32; 2]) {
        // Same existing grid and input handling; replace only the lens.
        scene.children.pop();
        // Replace the footer so the active renderer and settings
        // are unmistakable, including in screenshots.
        scene.children.pop();
        let [w, h] = size.map(|n| n as f32);
        let status = if self.bypass {
            "liquid-rust | OFF | 1/2/3: strength | Space: compare".to_string()
        } else {
            format!(
                "liquid-rust | Refraction {}/3 | Light frost | 1/2/3: strength",
                self.refraction
            )
        };
        scene.children.push(lab_text(
            [26.0, h - 38.0, w - 52.0, 24.0],
            &status,
            15.0,
            [230, 235, 245, 255],
        ));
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bypass_only_affects_local_scene() {
        for mode in [
            Mode::Preview,
            Mode::Lens {
                flat: true,
                optical: false,
            },
            Mode::Scene,
        ] {
            let mut state = State::new(mode, None, None);
            assert_eq!(state.key(57, mode.spec().initial), mode == Mode::Scene);
            assert_eq!(state.bypass, mode == Mode::Scene);
        }
    }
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
}
