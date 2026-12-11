//! Window layout contracts shared by future surface roles.
//! Protocol ownership remains in App until the xdg_toplevel is implemented.
#![allow(dead_code)]
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum WindowRole {LauncherOverlay,SettingsToplevel}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct WindowSpec {
    pub role:WindowRole,pub initial:[u32;2],pub minimum:[u32;2],pub resizable:bool,
}
impl WindowSpec {
    pub fn settings()->Self {
        Self{role:WindowRole::SettingsToplevel,initial:[900,600],minimum:[520,320],resizable:true}
    }
    pub fn constrain(self,size:[u32;2])->[u32;2] {
        if self.resizable {[size[0].max(self.minimum[0]),size[1].max(self.minimum[1])]} else {self.initial}
    }
}
