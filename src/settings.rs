use serde::{Deserialize, Serialize};
use std::{fs, io::{self, Write}, path::PathBuf, os::unix::fs::OpenOptionsExt};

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
    pub model_id: Option<String>,
    pub effort: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self { binary:"codex".into(), recent:vec![], opacity:0.96, radius:14.0,
            accent:"Red".into(), low_power:false, background:"White".into(), photo:false, blur:0.0, dim:0.0, auto_connect:true, schema:1, model_id:None, effort:None }
    }
}

pub fn file() -> Option<PathBuf> {
    let root = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from)
        .filter(|p| p.is_absolute()).or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".config")))?;
    Some(root.join("codespace/settings.json"))
}

impl Settings {
    pub fn load() -> Self {
        let mut s = file().and_then(|p|fs::read(p).ok()).and_then(|v|serde_json::from_slice::<Self>(&v).ok()).unwrap_or_default();
        if s.schema==0 { if s.accent=="Silver" {s.accent="Red".into();} if (s.opacity-0.89).abs()<0.001{s.opacity=0.96;} s.schema=1; }
        s.opacity=s.opacity.clamp(0.65,1.0); s.radius=s.radius.clamp(0.0,24.0); s.recent.truncate(20); s.blur=s.blur.clamp(0.0,30.0);s.dim=s.dim.clamp(0.0,0.8); s
    }
    pub fn save(&self) -> io::Result<()> {
        let p=file().ok_or_else(||io::Error::new(io::ErrorKind::NotFound,"No config home"))?;
        fs::create_dir_all(p.parent().unwrap())?;
        let tmp=p.with_extension(format!("{}.tmp",std::process::id()));
        let bytes=serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        let mut f=fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
        let result=(|| { f.write_all(&bytes)?; f.sync_all()?; fs::rename(&tmp,&p) })();
        if result.is_err() { let _=fs::remove_file(tmp); }
        result
    }
    pub fn remember(&mut self, path: String) {
        self.recent.retain(|p|p!=&path);
        self.recent.insert(0,path); self.recent.truncate(20);
    }
}
