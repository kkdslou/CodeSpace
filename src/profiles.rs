use std::{fs,io,path::PathBuf,os::unix::fs::{MetadataExt,PermissionsExt}};
pub const COUNT:usize=3;
#[derive(Debug,Clone,serde::Serialize,serde::Deserialize,PartialEq,Eq)]
pub struct Identity {pub email:String,pub workspace:String,pub plan:String,pub user_id:String}
fn bounded(v:Option<&str>)->String{v.unwrap_or("").chars().filter(|c|!c.is_control()).take(254).collect()}
impl Identity{
    pub fn from_response(r:&serde_json::Value)->Option<Self>{
        let a=&r["account"];
        if a["type"].as_str()!=Some("chatgpt"){return None;}
        let result=Self{email:bounded(a["email"].as_str()),workspace:bounded(a["workspaceName"].as_str()),plan:bounded(a["planType"].as_str()),user_id:bounded(r["userId"].as_str())};
        if result.email.is_empty()&&result.user_id.is_empty(){return None;}
        Some(result)
    }
    pub fn label(&self,show_email:bool)->String{
        if !self.email.is_empty(){if show_email{return self.email.clone();}return self.email.split('@').next().unwrap_or(&self.email).to_owned();}
        if !self.workspace.is_empty(){return self.workspace.clone();}
        "ChatGPT account".into()
    }
    pub fn same_user(&self,other:&Self)->bool{
        if !self.user_id.is_empty()&&!other.user_id.is_empty(){return self.user_id==other.user_id;}
        !self.email.is_empty()&&self.email.eq_ignore_ascii_case(&other.email)
    }
}
pub fn existing(index:usize)->bool{
    if index==0{return true;}
    if index>=COUNT{return false;}
    crate::settings::file().and_then(|p|p.parent().map(|p|p.join("profiles").join(format!("profile-{}",index+1)))).is_some_and(|p|fs::symlink_metadata(p).is_ok_and(|m|m.is_dir()))
}
// Read account metadata only through the official app-server; do not inspect auth.json.
pub fn probe(binary:String,index:usize)->Result<Option<Identity>,String>{
    let home=home(index).map_err(|e|e.to_string())?;
    let s=crate::codex::Session::start(binary,home);
    s.send(crate::codex::request(1,"initialize",serde_json::json!({"clientInfo":{"name":"codespace","title":"CodeSpace","version":env!("CARGO_PKG_VERSION")}})))?;
    let end=std::time::Instant::now()+std::time::Duration::from_secs(12);
    loop{
        let remain=end.saturating_duration_since(std::time::Instant::now());
        if remain.is_zero(){return Err("Account discovery timed out".into());}
        match s.events.recv_timeout(remain).map_err(|e|e.to_string())?{
            crate::codex::Event::Closed(e)=>return Err(e),
            crate::codex::Event::Frame(v)=>{
                if v["id"].as_u64()==Some(1){
                    if v.get("error").is_some(){return Err("Cannot initialize account discovery".into());}
                    s.send(serde_json::json!({"method":"initialized"}))?;
                    s.send(crate::codex::request(2,"account/read",serde_json::json!({"refreshToken":false})))?;
                }else if v["id"].as_u64()==Some(2){
                    if v.get("error").is_some(){return Err("Cannot read account".into());}
                    if !v["result"].is_object(){return Err("Invalid account response".into());}
                    return Ok(Identity::from_response(&v["result"]));
                }else if v["method"].is_string(){if let Some(id)=v.get("id"){s.send(crate::codex::deny_unknown(id.clone()))?;}}
            }
        }
    }
}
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
#[cfg(test)]mod tests{use super::*;#[test]fn primary_keeps_existing_home(){assert!(home(0).unwrap().is_none());assert!(home(3).is_err());}}

#[cfg(test)]mod identity_tests{
    use super::*;use serde_json::json;
    #[test]fn requires_real_account(){assert!(Identity::from_response(&json!({"account":null})).is_none());assert!(Identity::from_response(&json!({"account":{"type":"apiKey"}})).is_none());assert!(Identity::from_response(&json!({"account":{"type":"chatgpt"}})).is_none());}
    #[test]fn server_label_and_duplicate(){let a=Identity::from_response(&json!({"account":{"type":"chatgpt","email":"alice@example.test","planType":"plus"},"userId":"u1"})).unwrap();let b=Identity::from_response(&json!({"account":{"type":"chatgpt","email":"other@example.test"},"userId":"u1"})).unwrap();assert_eq!(a.label(false),"alice");assert_eq!(a.label(true),"alice@example.test");assert!(a.same_user(&b));}
}
