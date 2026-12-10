use serde::{Deserialize, Serialize};
use std::{io, path::PathBuf};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProfilePrefs {pub recent:Vec<String>,pub model_id:Option<String>,pub effort:Option<String>}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub binary: String,
    pub recent: Vec<String>,
    pub opacity: f32,
    pub radius: f32,
    pub accent: String,
    pub low_power: bool,
    pub background: String,
    pub photo: bool,
    pub blur: f32,
    pub dim: f32,
    pub auto_connect: bool,
    #[serde(default)]
    pub schema: u32,
    pub button_radius: f32,
    pub input_radius: f32,
    pub sidebar_width: f32,
    pub ui_scale: f32,
    pub chat_size: f32,
    pub spacing: f32,
    pub borders: bool,
    pub sidebar_visible: bool,
    pub photo_fit: String,
    pub font_family: String,
    pub show_status: bool,
    pub panel_color: String,
    pub button_padding: f32,
    pub border_width: f32,
    pub photo_saturation: f32,
    pub remember_projects: bool,
    pub show_copy: bool,
    pub show_model_picker: bool,
    pub show_console: bool,
    pub restore_project: bool,
    pub show_email: bool,
    pub history_chunk: usize,
    pub idle_poll_ms: u64,
    pub auto_check_updates: bool,
    pub auto_install_updates: bool,
    pub preview_updates: bool,
    pub auto_refresh_models: bool,
    pub active_profile:usize,
    pub profile_prefs:[ProfilePrefs;3],
    pub identities:[Option<crate::profiles::Identity>;3],
    pub projects:[Vec<crate::projects::Project>;3],
    pub model_id: Option<String>,
    pub effort: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self { binary:"codex".into(), recent:vec![], opacity:0.96, radius:14.0,
            accent:"Red".into(), low_power:false, background:"White".into(), photo:false, blur:0.0, dim:0.0, auto_connect:true, schema:2, button_radius:12.0, input_radius:12.0, sidebar_width:248.0, ui_scale:1.0, chat_size:15.0, spacing:12.0, borders:true, sidebar_visible:true, photo_fit:"Cover".into(), font_family:"System".into(), show_status:false, panel_color:"Auto".into(), button_padding:9.0, border_width:1.0, photo_saturation:1.0, remember_projects:true, show_copy:true, show_model_picker:true, show_console:true, restore_project:true, show_email:false, history_chunk:24000, idle_poll_ms:500, auto_check_updates:true, auto_install_updates:false, preview_updates:true, auto_refresh_models:true, active_profile:0, profile_prefs:std::array::from_fn(|_|ProfilePrefs::default()), identities:std::array::from_fn(|_|None), projects:std::array::from_fn(|_|vec![]), model_id:None, effort:None }
    }
}

pub fn file() -> Option<PathBuf> {
    let root = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from)
        .filter(|p| p.is_absolute()).or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".config")))?;
    Some(root.join("codespace/settings.json"))
}

impl Settings {
    pub fn load() -> Self {
        let mut s = file().and_then(|p|crate::storage::read_bounded(&p,4*1024*1024).ok()).and_then(|v|serde_json::from_slice::<Self>(&v).ok()).unwrap_or_default();
        if s.schema==0 { if s.accent=="Silver" {s.accent="Red".into();} if (s.opacity-0.89).abs()<0.001{s.opacity=0.96;} s.schema=1; } if s.schema<2 { s.schema=2; }
        s.opacity=s.opacity.clamp(0.65,1.0); s.radius=s.radius.clamp(0.0,24.0); s.recent.truncate(20); s.blur=s.blur.clamp(0.0,30.0);s.dim=s.dim.clamp(0.0,0.8); s.button_radius=s.button_radius.clamp(0.0,24.0);s.input_radius=s.input_radius.clamp(0.0,24.0);s.sidebar_width=s.sidebar_width.clamp(210.0,340.0);s.ui_scale=s.ui_scale.clamp(0.85,1.25);s.chat_size=s.chat_size.clamp(12.0,22.0);s.spacing=s.spacing.clamp(6.0,24.0);s.history_chunk=s.history_chunk.clamp(8000,64000);s.idle_poll_ms=s.idle_poll_ms.clamp(250,1500);s.button_padding=s.button_padding.clamp(6.0,16.0);s.border_width=s.border_width.clamp(0.0,3.0);s.photo_saturation=s.photo_saturation.clamp(0.0,1.5);s.active_profile=s.active_profile.min(2);for list in &mut s.projects{list.truncate(crate::projects::MAX_PROJECTS);list.retain(|p|!p.roots.is_empty()&&p.roots.len()<=crate::projects::MAX_ROOTS&&p.name.chars().count()<=80&&p.id.len()<=64);}for p in &mut s.profile_prefs{p.recent.truncate(20);if !s.remember_projects{p.recent.clear();}}if !s.remember_projects{s.recent.clear();}s
    }
    pub fn save(&self) -> io::Result<()> {
        let p=file().ok_or_else(||io::Error::new(io::ErrorKind::NotFound,"No config home"))?;
        let bytes=serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        crate::storage::write_private(&p,&bytes)
    }

    pub fn clear_active_preferences(&mut self){
        self.recent.clear();self.model_id=None;self.effort=None;
        self.profile_prefs[self.active_profile]=ProfilePrefs::default();self.projects[self.active_profile].clear();
    }
    pub fn switch_profile(&mut self,index:usize){
        if index>=3||index==self.active_profile{return;}
        self.profile_prefs[self.active_profile]=ProfilePrefs{recent:std::mem::take(&mut self.recent),model_id:self.model_id.take(),effort:self.effort.take()};
        self.active_profile=index;
        let next=self.profile_prefs[index].clone();
        self.recent=next.recent;self.model_id=next.model_id;self.effort=next.effort;
        if !self.remember_projects{self.recent.clear();}
    }
    pub fn remember(&mut self, path: String) {
        if !self.remember_projects{return;}
        self.recent.retain(|p|p!=&path);
        self.recent.insert(0,path); self.recent.truncate(20);
    }
}

#[cfg(test)]mod tests{use super::*;#[test]fn profiles_keep_preferences_separate(){let mut s=Settings::default();s.recent.push("one".into());s.model_id=Some("model-a".into());s.switch_profile(1);assert!(s.recent.is_empty());assert!(s.model_id.is_none());s.recent.push("two".into());s.switch_profile(0);assert_eq!(s.recent,vec!["one"]);assert_eq!(s.model_id.as_deref(),Some("model-a"));s.switch_profile(1);assert_eq!(s.recent,vec!["two"]);}}

#[cfg(test)]mod isolation_tests{use super::*;#[test]fn clearing_selected_slot_does_not_touch_other(){let mut s=Settings::default();s.recent.push("old".into());s.switch_profile(1);s.recent.push("other".into());s.switch_profile(0);s.clear_active_preferences();assert!(s.recent.is_empty());s.switch_profile(1);assert_eq!(s.recent,vec!["other"]);}}
