//! Built-in appearance presets. Geometry and animation do not belong here.
//! Additional light/dark palettes can be added here.
use super::GlassParams;
use glyphon::Color;
use serde::Deserialize;

#[derive(Clone,Copy,Debug,Default,PartialEq,Eq,Deserialize)]
#[serde(rename_all="kebab-case")]
pub enum Theme {
    #[default]
    #[serde(alias="macos-style")]
    Light,
}

#[derive(Clone,Copy,Debug,PartialEq)]
pub struct Palette {
    pub foreground:[u8;3],
    pub secondary:[u8;3],
    pub symbol:[u8;3],
    pub accent:[u8;3],
    pub on_accent:[u8;3],
    pub icon_tile:[u8;3],
    pub icon_tile_shadow:f32,
}
impl Palette {
    pub const LIGHT:Self=Self{
        foreground:[34,48,57],
        secondary:[75,94,105],
        symbol:[69,84,93],
        accent:[57,111,200],
        on_accent:[255,255,255],
        icon_tile:[255,255,255],
        icon_tile_shadow:0.07,
    };
    pub fn color(rgb:[u8;3],alpha:u8)->Color{Color::rgba(rgb[0],rgb[1],rgb[2],alpha)}
    pub fn uniforms(self)->[[f32;4];5]{
        let pack=|v:[u8;3],a:f32|[v[0] as f32/255.0,v[1] as f32/255.0,v[2] as f32/255.0,a];
        [pack(self.foreground,1.0),pack(self.secondary,1.0),
         pack(self.symbol,1.0),pack(self.accent,1.0),pack(self.icon_tile,self.icon_tile_shadow)]
    }
}
impl Theme {
    pub fn apply(self,mut p:GlassParams)->GlassParams{
        match self {
            Self::Light=>{
                p.palette=Palette::LIGHT;
                p.tint_rgb=[1.0;3];
                p.base_alpha=0.82;
                p.edge_alpha_scale=1.0;
                p.highlight_strength=0.0;
                p.outline_width=0.8;
                p.outline_opacity=0.52;
                p.outline_rgb=[118.0/255.0;3];
                p.shadow_opacity=0.23;
                p.shadow_softness=9.0;
                p.shadow_offset_y=4.0;
            }
        }
        p
    }
}

#[cfg(test)]mod tests{use super::*;#[test]fn light_material_is_neutral_white(){let p=Theme::Light.apply(GlassParams::default());assert_eq!(p.tint_rgb,[1.0;3]);assert_eq!(p.base_alpha,0.82);assert_eq!(p.outline_rgb[0],p.outline_rgb[2]);}}
