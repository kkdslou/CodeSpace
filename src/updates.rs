use serde_json::Value;
use sha2::{Digest,Sha256};
use std::{fs,io::{Read,Write},path::{Path,PathBuf},os::unix::fs::{MetadataExt,PermissionsExt},process::{Command,Stdio}};
pub const RELEASES:&str="https://github.com/kkdslou/CodeSpace/releases";
const MAX_IMAGE:u64=512*1024*1024;
#[derive(Debug,Clone)]
pub struct Release{pub version:String,name:String,size:u64,digest:String}
fn version(s:&str)->Option<[u64;3]>{
    let v=s.strip_prefix('v').unwrap_or(s).split('.').map(str::parse::<u64>).collect::<Result<Vec<_>,_>>().ok()?;
    v.try_into().ok()
}
fn curl()->Command{
    let mut c=Command::new("curl");
    c.env_remove("LD_LIBRARY_PATH").args(["--disable","--fail","--silent","--show-error","--proto","=https","--proto-redir","=https","--connect-timeout","10"]);
    c
}
fn valid_digest(s:&str)->bool{s.len()==64&&s.bytes().all(|b|b.is_ascii_hexdigit())}
fn release(r:&Value,preview:bool)->Option<Release>{
    if r["draft"].as_bool()!=Some(false)||(!preview&&r["prerelease"].as_bool()!=Some(false)){return None;}
    let v=version(r["tag_name"].as_str()?)?;
    let ver=format!("{}.{}.{}",v[0],v[1],v[2]);
    if r["tag_name"].as_str()!=Some(format!("v{ver}").as_str()){return None;}
    let name=format!("CodeSpace-{ver}-x86_64.AppImage");
    let asset=r["assets"].as_array()?.iter().find(|a|a["name"].as_str()==Some(name.as_str())&&a["state"].as_str()==Some("uploaded"))?;
    let size=asset["size"].as_u64()?;
    let digest=asset["digest"].as_str()?.strip_prefix("sha256:")?;
    if size<1024||size>MAX_IMAGE||!valid_digest(digest){return None;}
    Some(Release{version:ver,name,size,digest:digest.to_ascii_lowercase()})
}
pub fn check(preview:bool)->Result<Option<Release>,String>{
    let out=curl().args(["--max-time","20","--max-filesize","2000000","https://api.github.com/repos/kkdslou/CodeSpace/releases?per_page=30"]).output().map_err(|e|e.to_string())?;
    if !out.status.success()||out.stdout.len()>2_000_000{return Err("Could not read GitHub releases.".into());}
    let data:Value=serde_json::from_slice(&out.stdout).map_err(|e|e.to_string())?;
    let current=version(env!("CARGO_PKG_VERSION")).ok_or("Invalid local version")?;
    Ok(data.as_array().ok_or("Invalid releases response")?.iter().filter_map(|r|release(r,preview)).filter(|r|version(&r.version).is_some_and(|v|v>current)).max_by_key(|r|version(&r.version)))
}
fn image_path()->Result<PathBuf,String>{
    let p=PathBuf::from(std::env::var_os("APPIMAGE").ok_or("Run the AppImage to enable in-place updates.")?);
    if !p.is_absolute(){return Err("Invalid AppImage path.".into());}
    let m=fs::symlink_metadata(&p).map_err(|e|e.to_string())?;
    if !m.is_file()||m.uid()!=unsafe{libc::geteuid()}||m.mode()&0o6000!=0{return Err("AppImage must be a regular file owned by you.".into());}
    if unsafe{libc::geteuid()}==0{return Err("Do not run CodeSpace as root.".into());}
    let mut header=[0u8;12];fs::File::open(&p).and_then(|mut f|f.read_exact(&mut header)).map_err(|e|e.to_string())?;
    if !appimage_header(&header){return Err("Not a supported AppImage.".into());}
    Ok(p)
}
fn appimage_header(h:&[u8;12])->bool{&h[..4]==b"\x7fELF"&&&h[8..11]==b"AI\x02"}
fn verify(path:&Path,r:&Release)->Result<(),String>{
    let mut f=fs::File::open(path).map_err(|e|e.to_string())?;
    if f.metadata().map_err(|e|e.to_string())?.len()!=r.size{return Err("Download size mismatch.".into());}
    let mut header=[0u8;12];f.read_exact(&mut header).map_err(|e|e.to_string())?;
    if !appimage_header(&header){return Err("Invalid AppImage header.".into());}
    let mut hasher=Sha256::new();hasher.update(header);
    let mut buf=[0u8;65536];loop{let n=f.read(&mut buf).map_err(|e|e.to_string())?;if n==0{break;}hasher.update(&buf[..n]);}
    if format!("{:x}",hasher.finalize())!=r.digest{return Err("SHA-256 verification failed.".into());}
    Ok(())
}
pub fn install(r:Release)->Result<String,String>{
    let current=version(env!("CARGO_PKG_VERSION")).ok_or("Invalid version")?;
    if !version(&r.version).is_some_and(|v|v>current)||!valid_digest(&r.digest)||r.size>MAX_IMAGE{return Err("Invalid update metadata.".into());}
    let path=image_path()?;
    let dir=path.parent().ok_or("Missing application directory")?;
    let original=fs::symlink_metadata(&path).map_err(|e|e.to_string())?;
    let mut tmp=tempfile::Builder::new().prefix(".codespace-update-").tempfile_in(dir).map_err(|e|e.to_string())?;
    let url=format!("https://github.com/kkdslou/CodeSpace/releases/download/v{}/{}",r.version,r.name);
    let mut child=curl().args(["--location","--max-redirs","5","--max-time","900","--max-filesize",&r.size.to_string(),&url]).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e|e.to_string())?;
    let result=(||{
        let stdout=child.stdout.take().ok_or("Missing download stream")?;
        let n=std::io::copy(&mut stdout.take(r.size+1),tmp.as_file_mut()).map_err(|e|e.to_string())?;
        if n!=r.size{return Err("Incomplete or oversized download.".to_owned());}
        if !child.wait().map_err(|e|e.to_string())?.success(){return Err("Download failed.".into());}
        tmp.as_file_mut().flush().map_err(|e|e.to_string())?;
        verify(tmp.path(),&r)?;
        tmp.as_file().set_permissions(fs::Permissions::from_mode(0o700)).map_err(|e|e.to_string())?;
        tmp.as_file().sync_all().map_err(|e|e.to_string())?;
        let now=fs::symlink_metadata(&path).map_err(|e|e.to_string())?;
        if original.ino()!=now.ino()||original.dev()!=now.dev()||!now.is_file(){return Err("AppImage changed during update.".into());}
        let backup=dir.join(format!("CodeSpace-{}.backup.AppImage",env!("CARGO_PKG_VERSION")));
        fs::hard_link(&path,&backup).map_err(|e|format!("Cannot create rollback copy: {e}"))?;
        if let Err(e)=tmp.persist(&path){let _=fs::remove_file(&backup);return Err(format!("Cannot replace AppImage: {e}"));}
        let _=fs::File::open(dir).and_then(|f|f.sync_all());
        Ok(format!("Version {} installed. Close and reopen the same AppImage. Backup: {}",r.version,backup.file_name().unwrap_or_default().to_string_lossy()))
    })();
    if result.is_err(){let _=child.kill();let _=child.wait();}
    result
}
#[cfg(test)]mod tests{
    use super::*;
    use serde_json::json;
    #[test]fn numeric_versions(){assert!(version("v0.10.0")>version("0.9.0"));assert!(version("v0.7.0-beta").is_none());}
    #[test]fn release_requires_exact_asset_and_digest(){
        let r=json!({"tag_name":"v1.0.0","draft":false,"prerelease":true,"assets":[{"name":"CodeSpace-1.0.0-x86_64.AppImage","state":"uploaded","size":2048,"digest":format!("sha256:{}","a".repeat(64))}]});
        assert!(release(&r,true).is_some());assert!(release(&r,false).is_none());
        let mut bad=r.clone();bad["assets"][0]["name"]=json!("other.AppImage");assert!(release(&bad,true).is_none());
        let mut bad=r;bad["assets"][0]["digest"]=json!("sha256:abc");assert!(release(&bad,true).is_none());
    }
    #[test]fn rejects_wrong_header(){assert!(!appimage_header(&[0;12]));}
    #[test]fn checksum_verification(){
        let mut f=tempfile::NamedTempFile::new().unwrap();
        let mut bytes=vec![0;2048];bytes[..4].copy_from_slice(b"\x7fELF");bytes[8..11].copy_from_slice(b"AI\x02");f.write_all(&bytes).unwrap();
        let mut r=Release{version:"1.0.0".into(),name:"CodeSpace-1.0.0-x86_64.AppImage".into(),size:2048,digest:format!("{:x}",Sha256::digest(&bytes))};
        assert!(verify(f.path(),&r).is_ok());r.digest="0".repeat(64);assert!(verify(f.path(),&r).is_err());
    }
}
