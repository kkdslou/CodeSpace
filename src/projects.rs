use serde::{Serialize,Deserialize};
use std::{path::{Path,PathBuf},fs,os::unix::fs::{MetadataExt,PermissionsExt}};
pub const MAX_PROJECTS:usize=32;
pub const MAX_ROOTS:usize=12;
#[derive(Debug,Clone,Serialize,Deserialize,PartialEq,Eq)]
pub struct Project{pub id:String,pub name:String,pub roots:Vec<String>,#[serde(default)]pub archived:bool}
pub fn directory(path:&str)->Result<String,String>{
    if path.len()>1024||path.chars().any(char::is_control)||!Path::new(path).is_absolute(){return Err("Enter an absolute directory path.".into());}
    let p=fs::canonicalize(path).map_err(|e|format!("Cannot open directory: {e}"))?;
    if !p.is_dir(){return Err("Choose a directory, not a file.".into());}
    let p=p.into_os_string().into_string().map_err(|_|"Directory name is not valid UTF-8.")?;
    if p.len()>1024{return Err("Directory path is too long.".into());}Ok(p)
}
pub fn name(s:&str)->Result<String,String>{
    let s=s.trim();if s.is_empty()||s.chars().count()>80||s.chars().any(char::is_control){return Err("Enter a name (1–80 characters).".into());}Ok(s.into())
}
pub fn create_subfolder(parent:&str,folder:&str)->Result<String,String>{
    let parent=directory(parent)?;let folder=name(folder)?;
    if folder=="."||folder==".."||folder.contains('/')||folder.contains('\\'){return Err("Use a single folder name.".into());}
    let p=Path::new(&parent).join(folder);fs::create_dir(&p).map_err(|e|format!("Cannot create folder: {e}"))?;
    directory(p.to_str().ok_or("Invalid directory name")?)
}
pub fn validate_roots(roots:&[String])->Result<Vec<String>,String>{
    if roots.is_empty()||roots.len()>MAX_ROOTS{return Err("Choose 1–12 directories.".into());}
    let mut result=vec![];for p in roots{let p=directory(p)?;if !result.contains(&p){result.push(p);}}Ok(result)
}
pub fn chat_home(index:usize)->Result<String,String>{
    if index>=crate::profiles::COUNT{return Err("Invalid account slot.".into());}
    let root=crate::settings::file().and_then(|p|p.parent().map(Path::to_path_buf)).ok_or("No config directory.")?;
    fs::create_dir_all(root.parent().ok_or("Invalid config directory")?).map_err(|e|e.to_string())?;
    let base=root.join("conversation-workspaces");let path=base.join(format!("account-{}",index+1));
    for p in [root,base,path.clone()]{
        match fs::create_dir(&p){Ok(())=>{},Err(e) if e.kind()==std::io::ErrorKind::AlreadyExists=>{},Err(e)=>return Err(e.to_string())}
        let m=fs::symlink_metadata(&p).map_err(|e|e.to_string())?;
        if !m.is_dir()||m.uid()!=unsafe{libc::geteuid()}{return Err("Invalid private conversation directory.".into());}
        fs::set_permissions(&p,fs::Permissions::from_mode(0o700)).map_err(|e|e.to_string())?;
    }
    directory(path.to_str().ok_or("Invalid directory")?)
}
pub fn is_chat_home(p:&str,index:usize)->bool{chat_home(index).is_ok_and(|x|x==p)}
pub fn write_safe(roots:&[String])->bool{
    if roots.is_empty(){return false;}
    let home=std::env::var_os("HOME").map(PathBuf::from).and_then(|p|fs::canonicalize(p).ok());
    let config=crate::settings::file().and_then(|p|p.parent().and_then(|p|fs::canonicalize(p).ok()));
    roots.iter().all(|r|{
        let p=Path::new(r);if directory(r).as_deref()!=Ok(r.as_str()){return false;}
        if p.parent().is_none()||home.as_ref().is_some_and(|h|h.starts_with(p))||config.as_ref().is_some_and(|h|h.starts_with(p)||p.starts_with(h)){return false;}
        let parent=p.parent().unwrap();let (Ok(a),Ok(b))=(fs::metadata(p),fs::metadata(parent))else{return false;};
        if a.dev()!=b.dev(){return false;}
        if ["/etc","/usr","/bin","/sbin","/var","/boot","/dev","/proc","/sys","/run","/lib","/lib64","/root","/mnt","/media"].iter().any(|x|p==Path::new(x))||["/etc","/usr","/bin","/sbin","/var","/boot","/dev","/proc","/sys","/lib","/lib64","/root"].iter().any(|x|p.starts_with(x)){return false;}
        true
    })
}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn validates_deduplicates(){let d=tempfile::tempdir().unwrap();let p=d.path().to_str().unwrap().to_owned();assert_eq!(validate_roots(&[p.clone(),p.clone()]).unwrap(),vec![p]);assert!(validate_roots(&["relative".into()]).is_err());}
    #[test]fn folder_creation_is_scoped(){let d=tempfile::tempdir().unwrap();let p=d.path().to_str().unwrap();assert!(create_subfolder(p,"../bad").is_err());assert!(create_subfolder(p,"new").is_ok());assert!(create_subfolder(p,"new").is_err());}
    #[test]fn broad_root_is_readonly(){assert!(!write_safe(&["/".into()]));assert!(!write_safe(&[]));}
}
