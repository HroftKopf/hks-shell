//! Built-in appearance presets. Geometry and animation do not belong here.
//! White and Black can be added as additional enum variants and palettes.
use super::GlassParams;
use glyphon::Color;
use serde::Deserialize;

#[derive(Clone,Copy,Debug,Default,PartialEq,Eq,Deserialize)]
#[serde(rename_all="kebab-case")]
pub enum Theme {
    #[default]
    MacosStyle,
}

#[derive(Clone,Copy,Debug,PartialEq)]
pub struct Palette {
    pub foreground:[u8;3],
    pub secondary:[u8;3],
    pub symbol:[u8;3],
    pub accent:[u8;3],
    pub on_accent:[u8;3],
    pub expanded_opacity:f32,
    pub icon_tile:[u8;3],
    pub icon_tile_shadow:f32,
}
impl Palette {
    pub const MACOS:Self=Self{
        foreground:[34,48,57],
        secondary:[75,94,105],
        symbol:[69,84,93],
        accent:[57,111,200],
        on_accent:[255,255,255],
        expanded_opacity:0.50,
        icon_tile:[255,255,255],
        icon_tile_shadow:0.07,
    };
    pub fn color(rgb:[u8;3],alpha:u8)->Color{Color::rgba(rgb[0],rgb[1],rgb[2],alpha)}
    pub fn uniforms(self)->[[f32;4];5]{
        let pack=|v:[u8;3],a:f32|[v[0] as f32/255.0,v[1] as f32/255.0,v[2] as f32/255.0,a];
        [pack(self.foreground,self.expanded_opacity),pack(self.secondary,1.0),
         pack(self.symbol,1.0),pack(self.accent,1.0),pack(self.icon_tile,self.icon_tile_shadow)]
    }
}
impl Theme {
    pub fn apply(self,mut p:GlassParams)->GlassParams{
        match self {
            Self::MacosStyle=>{
                p.palette=Palette::MACOS;
                p.tint_rgb=[234.0/255.0,245.0/255.0,250.0/255.0];
                p.base_alpha=0.82;
                p.edge_alpha_scale=1.0;
                p.highlight_strength=0.0;
                p.outline_width=0.8;
                p.outline_opacity=0.52;
                p.outline_rgb=[103.0/255.0,121.0/255.0,132.0/255.0];
                p.shadow_opacity=0.23;
                p.shadow_softness=9.0;
                p.shadow_offset_y=4.0;
            }
        }
        p
    }
}
