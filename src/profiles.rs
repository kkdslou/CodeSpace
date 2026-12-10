use std::{fs,io,path::PathBuf,os::unix::fs::{MetadataExt,PermissionsExt}};
pub const COUNT:usize=3;
pub fn label(index:usize)->String{format!("Profile {}",index+1)}
// Profile 1 deliberately preserves the pre-existing Codex home. Additional
// profiles have independent directories and use Codex's file credential store.
pub fn home(index:usize)->io::Result<Option<PathBuf>>{
    if index==0{return Ok(None);}
    if index>=COUNT{return Err(io::Error::new(io::ErrorKind::InvalidInput,"Invalid profile"));}
    let root=crate::settings::file().and_then(|p|p.parent().map(|p|p.to_path_buf())).ok_or_else(||io::Error::new(io::ErrorKind::NotFound,"No config home"))?;
    let dir=root.join("profiles").join(format!("profile-{}",index+1));
    for path in [root.clone(),root.join("profiles"),dir.clone()]{
        match fs::create_dir(&path){Ok(())=>{},Err(e) if e.kind()==io::ErrorKind::AlreadyExists=>{},Err(e) if e.kind()==io::ErrorKind::NotFound=>{fs::create_dir_all(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;fs::create_dir(&path)?;},Err(e)=>return Err(e)}
        let meta=fs::symlink_metadata(&path)?;
        if !meta.is_dir()||meta.uid()!=unsafe{libc::geteuid()}{return Err(io::Error::new(io::ErrorKind::PermissionDenied,"Profile directory is not private"));}
        fs::set_permissions(&path,fs::Permissions::from_mode(0o700))?;
    }
    Ok(Some(dir))
}
#[cfg(test)]mod tests{use super::*;#[test]fn primary_keeps_existing_home(){assert!(home(0).unwrap().is_none());assert!(home(3).is_err());assert_ne!(label(1),label(2));}}
