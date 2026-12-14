//! Ordered tree of positioned panel descriptions. Positive uniform scaling
//! preserves the local continuous contour; composition supports nested masks.
#![allow(dead_code)]
use super::panels::Panel;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect(pub [f32; 4]);
impl Rect {
    pub fn valid(self) -> bool {
        let [x, y, w, h] = self.0;
        self.0.iter().all(|v| v.is_finite())
            && w > 0.0
            && h > 0.0
            && (x + w).is_finite()
            && (y + h).is_finite()
    }
    pub fn intersect(self, other: Self) -> Option<Self> {
        if !self.valid() || !other.valid() {
            return None;
        }
        let [x, y, w, h] = self.0;
        let [a, b, c, d] = other.0;
        let left = x.max(a);
        let top = y.max(b);
        let right = (x + w).min(a + c);
        let bottom = (y + h).min(b + d);
        (right > left && bottom > top).then_some(Self([left, top, right - left, bottom - top]))
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Transform {
    pub origin: [f32; 2],
    pub scale: f32,
    pub opacity: f32,
}
impl Default for Transform {
    fn default() -> Self {
        Self {
            origin: [0.0; 2],
            scale: 1.0,
            opacity: 1.0,
        }
    }
}
impl Transform {
    pub(super) fn compose(self, child: Self) -> Self {
        Self {
            origin: [
                self.origin[0] + child.origin[0] * self.scale,
                self.origin[1] + child.origin[1] * self.scale,
            ],
            scale: self.scale * child.scale,
            opacity: self.opacity * child.opacity,
        }
    }
    pub(super) fn rect(self, r: Rect) -> Rect {
        let [x, y, w, h] = r.0;
        Rect([
            self.origin[0] + x * self.scale,
            self.origin[1] + y * self.scale,
            w * self.scale,
            h * self.scale,
        ])
    }
}
#[derive(Clone, Debug, Default)]
pub struct LayerNode {
    pub transform: Transform,
    pub clip: Option<Rect>,
    pub panel: Option<Panel>,
    pub label: Option<Label>,
    pub icon: Option<SceneIcon>,
    /// Clip this entire subtree by its panel's continuous outline.
    pub mask_to_panel: bool,
    /// Optional logical-pixel blur of this isolated subtree.
    pub blur: f32,
    /// Soft top edge of an isolated viewport, in local design pixels.
    pub fade_top: f32,
    /// A rounded header opening connected to an unmasked viewport below.
    pub mask_extend_below: bool,
    pub children: Vec<LayerNode>,
}
impl LayerNode {
    pub fn visit(&self, target: Rect, emit: &mut impl FnMut(Panel, Rect)) {
        self.walk(Transform::default(), target, emit);
    }
    fn walk(&self, parent: Transform, clip: Rect, emit: &mut impl FnMut(Panel, Rect)) {
        let t = parent.compose(self.transform);
        if !t.scale.is_finite()
            || t.scale <= 0.0
            || !t.opacity.is_finite()
            || t.opacity <= 0.0
            || !t.origin.iter().all(|v| v.is_finite())
        {
            return;
        }
        let clip = match self.clip {
            Some(local) => match clip.intersect(t.rect(local)) {
                Some(r) => r,
                None => return,
            },
            None => clip,
        };
        if let Some(mut panel) = self.panel {
            panel.rect = t.rect(Rect(panel.rect)).0;
            panel.radius *= t.scale;
            panel.outline_width *= t.scale;
            panel.shadow_softness *= t.scale;
            panel.opacity *= t.opacity.clamp(0.0, 1.0);
            emit(panel, clip);
        }
        for child in &self.children {
            child.walk(t, clip, emit);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn panel() -> Panel {
        Panel {
            rect: [0.0, 0.0, 20.0, 30.0],
            radius: 5.0,
            transition: 1.0,
            fill: [1.0; 4],
            outline: [1.0; 4],
            outline_width: 1.0,
            opacity: 1.0,
            shadow_softness: 0.0,
            glass: 0.0,
        }
    }
    #[test]
    fn child_inherits_transform_opacity_clip_and_order() {
        let root = LayerNode {
            transform: Transform {
                origin: [10.0, 20.0],
                scale: 2.0,
                opacity: 0.5,
            },
            clip: Some(Rect([0.0, 0.0, 40.0, 40.0])),
            panel: Some(panel()),
            mask_to_panel: false,
            blur: 0.0,
            fade_top: 0.0,
            mask_extend_below: false,
            label: None,
            icon: None,
            children: vec![LayerNode {
                transform: Transform {
                    origin: [5.0, 6.0],
                    scale: 1.0,
                    opacity: 0.5,
                },
                panel: Some(panel()),
                ..Default::default()
            }],
        };
        let mut out = Vec::new();
        root.visit(Rect([0.0, 0.0, 100.0, 100.0]), &mut |p, c| out.push((p, c)));
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].0.rect, [10.0, 20.0, 40.0, 60.0]);
        assert_eq!(out[1].0.rect, [20.0, 32.0, 40.0, 60.0]);
        assert_eq!(out[1].0.opacity, 0.25);
        assert_eq!(out[1].1, Rect([10.0, 20.0, 80.0, 80.0]));
    }
}

// An isolated group is rendered into transparent storage before its opacity
// and optional continuous mask are applied. Unlike visit(), overlap within
// the group does not get the group alpha applied separately to each child.
// Additional row alignment modes are opt-in; existing settings labels are unchanged.
pub const BOLD_LEFT: u8 = 4;
pub const COMPACT_WRAP: u8 = 5;
#[derive(Clone, Debug)]
pub struct Label {
    pub text: String,
    pub rect: Rect,
    pub font_size: f32,
    pub color: [u8; 4],
    pub input_caret: Option<bool>,
    pub row_align: u8,
    pub align_right: bool,
}
#[derive(Clone, Debug)]
pub struct SceneIcon {
    pub name: String,
    pub rect: Rect,
    pub opacity: f32,
}
#[derive(Clone, Copy, Debug)]
pub struct PositionedPanel {
    pub panel: Panel,
    pub geometry_scale: f32,
}
#[derive(Debug)]
pub enum CompositeCommand {
    Draw(PositionedPanel, Rect),
    Text(Label, Rect),
    Icon(SceneIcon, Rect),
    Begin {
        opacity: f32,
        mask: Option<PositionedPanel>,
        clip: Rect,
        blur: f32,
        fade_top: f32,
        mask_extend_below: bool,
    },
    End,
}
impl LayerNode {
    pub fn composition(&self, target: Rect) -> Vec<CompositeCommand> {
        let mut out = Vec::new();
        self.plan(Transform::default(), target, &mut out);
        out
    }
    fn plan(&self, parent: Transform, clip: Rect, out: &mut Vec<CompositeCommand>) {
        let opacity = self.transform.opacity.clamp(0.0, 1.0);
        let mut local = self.transform;
        local.opacity = 1.0;
        let t = parent.compose(local);
        if !t.scale.is_finite()
            || t.scale <= 0.0
            || !opacity.is_finite()
            || opacity <= 0.0
            || !t.origin.iter().all(|v| v.is_finite())
        {
            return;
        }
        let clip = match self.clip {
            Some(rect) => match clip.intersect(t.rect(rect)) {
                Some(r) => r,
                None => return,
            },
            None => clip,
        };
        let panel = self.panel.map(|mut p| {
            p.rect = t.rect(Rect(p.rect)).0;
            p.radius *= t.scale;
            p.outline_width *= t.scale;
            p.shadow_softness *= t.scale;
            PositionedPanel {
                panel: p,
                geometry_scale: t.scale,
            }
        });
        let mask = if self.mask_to_panel { panel } else { None };
        let blur = self.blur.max(0.0) * t.scale;
        let fade_top = self.fade_top.max(0.0) * t.scale;
        let isolate = mask.is_some()
            || blur > 0.01
            || fade_top > 0.01
            || (opacity < 1.0
                && (!self.children.is_empty()
                    || ([
                        self.panel.is_some(),
                        self.label.is_some(),
                        self.icon.is_some(),
                    ]
                    .into_iter()
                    .filter(|v| *v)
                    .count()
                        > 1)));
        if isolate {
            out.push(CompositeCommand::Begin {
                opacity,
                mask,
                clip,
                blur,
                fade_top,
                mask_extend_below: self.mask_extend_below,
            });
        }
        if let Some(mut p) = panel {
            if !isolate {
                p.panel.opacity *= opacity;
            }
            out.push(CompositeCommand::Draw(p, clip));
        }
        if let Some(mut label) = self.label.clone() {
            label.rect = t.rect(label.rect);
            label.font_size *= t.scale;
            if !isolate {
                label.color[3] = (label.color[3] as f32 * opacity).round() as u8;
            }
            out.push(CompositeCommand::Text(label, clip));
        }
        if let Some(mut icon) = self.icon.clone() {
            icon.rect = t.rect(icon.rect);
            if !isolate {
                icon.opacity *= opacity;
            }
            out.push(CompositeCommand::Icon(icon, clip));
        }
        for child in &self.children {
            child.plan(t, clip, out);
        }
        if isolate {
            out.push(CompositeCommand::End);
        }
    }
}
#[cfg(test)]
mod composite_tests {
    use super::*;
    fn panel() -> Panel {
        Panel {
            rect: [0.0, 0.0, 40.0, 50.0],
            radius: 10.0,
            transition: 1.0,
            fill: [1.0; 4],
            outline: [0.0; 4],
            outline_width: 0.0,
            opacity: 1.0,
            shadow_softness: 0.0,
            glass: 0.0,
        }
    }
    #[test]
    fn opacity_is_applied_to_group_not_to_each_draw() {
        let root = LayerNode {
            transform: Transform {
                opacity: 0.5,
                ..Default::default()
            },
            panel: Some(panel()),
            mask_to_panel: true,
            children: vec![LayerNode {
                panel: Some(panel()),
                ..Default::default()
            }],
            ..Default::default()
        };
        let commands = root.composition(Rect([0.0, 0.0, 100.0, 100.0]));
        assert_eq!(commands.len(), 4);
        assert!(matches!(
            commands[0],
            CompositeCommand::Begin {
                opacity: 0.5,
                mask: Some(_),
                ..
            }
        ));
        assert!(matches!(
            commands[1],
            CompositeCommand::Draw(
                PositionedPanel {
                    panel: Panel { opacity: 1.0, .. },
                    ..
                },
                _
            )
        ));
        assert!(matches!(
            commands[2],
            CompositeCommand::Draw(
                PositionedPanel {
                    panel: Panel { opacity: 1.0, .. },
                    ..
                },
                _
            )
        ));
        assert!(matches!(commands[3], CompositeCommand::End));
    }
}

#[cfg(test)]
mod transform_contract_tests {
    use super::*;
    #[test]
    fn invalid_rects_do_not_leak_into_clips() {
        let r = Rect([0.0, 0.0, 100.0, 100.0]);
        assert!(r.intersect(Rect([f32::NAN, 0.0, 20.0, 20.0])).is_none());
        assert!(r.intersect(Rect([0.0, 0.0, -1.0, 20.0])).is_none());
    }
    #[test]
    fn nested_scale_is_preserved_in_panel_command() {
        let panel = Panel {
            rect: [0.0, 0.0, 580.0, 54.0],
            radius: 27.0,
            transition: 1.0,
            fill: [1.0; 4],
            outline: [0.0; 4],
            outline_width: 0.9,
            opacity: 1.0,
            shadow_softness: 0.0,
            glass: 0.0,
        };
        let root = LayerNode {
            transform: Transform {
                scale: 2.0,
                ..Default::default()
            },
            children: vec![LayerNode {
                transform: Transform {
                    scale: 1.5,
                    ..Default::default()
                },
                panel: Some(panel),
                ..Default::default()
            }],
            ..Default::default()
        };
        let plan = root.composition(Rect([0.0, 0.0, 2000.0, 1000.0]));
        let CompositeCommand::Draw(p, _) = &plan[0] else {
            panic!("expected panel")
        };
        assert_eq!(p.geometry_scale, 3.0);
        assert_eq!(p.panel.rect[3], 162.0);
        assert_eq!(p.panel.radius, 81.0);
    }
}

#[cfg(test)]
mod viewport_fade_tests {
    use super::*;
    #[test]
    fn fade_is_isolated_and_scaled_with_viewport() {
        let n = LayerNode {
            clip: Some(Rect([5.0, 40.0, 100.0, 200.0])),
            fade_top: 18.0,
            transform: Transform {
                scale: 1.2,
                ..Default::default()
            },
            ..Default::default()
        };
        let plan = n.composition(Rect([0.0, 0.0, 500.0, 500.0]));
        match &plan[0] {
            CompositeCommand::Begin {
                fade_top,
                clip,
                mask,
                ..
            } => {
                assert!((*fade_top - 21.6).abs() < 0.001);
                assert_eq!(clip.0[1], 48.0);
                assert!(mask.is_none());
            }
            _ => panic!("expected isolated viewport"),
        }
        assert!(matches!(plan.last(), Some(CompositeCommand::End)));
    }
}
