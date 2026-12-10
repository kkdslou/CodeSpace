use serde_json::Value;
use sha2::{Digest,Sha256};
use std::{fs,io::{Read,Write},path::{Path,PathBuf},os::unix::{fs::{MetadataExt,PermissionsExt,OpenOptionsExt},io::AsRawFd},process::{Command,Stdio}};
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
fn private_dir(path:&Path)->Result<(),String>{
    match fs::create_dir(path){
        Ok(())=>{},Err(e) if e.kind()==std::io::ErrorKind::AlreadyExists=>{},Err(e)=>return Err(e.to_string())
    }
    let m=fs::symlink_metadata(path).map_err(|e|e.to_string())?;
    if !m.is_dir()||m.uid()!=unsafe{libc::geteuid()}{return Err("Invalid private update directory.".into());}
    fs::set_permissions(path,fs::Permissions::from_mode(0o700)).map_err(|e|e.to_string())
}
fn update_dir()->Result<PathBuf,String>{
    let settings=crate::settings::file().ok_or("No config directory available.")?;
    let root=settings.parent().ok_or("Invalid config directory.")?;
    fs::create_dir_all(root.parent().ok_or("Invalid config parent.")?).map_err(|e|e.to_string())?;
    private_dir(root)?;
    let dir=root.join("updates");private_dir(&dir)?;Ok(dir)
}
fn lock_updates(dir:&Path)->Result<fs::File,String>{
    let f=fs::OpenOptions::new().write(true).create(true).mode(0o600)
        .custom_flags(libc::O_NOFOLLOW|libc::O_NONBLOCK).open(dir.join("install.lock")).map_err(|e|e.to_string())?;
    let meta=f.metadata().map_err(|e|e.to_string())?;
    if !meta.is_file()||meta.uid()!=unsafe{libc::geteuid()}{return Err("Invalid update lock.".into());}
    if unsafe{libc::flock(f.as_raw_fd(),libc::LOCK_EX|libc::LOCK_NB)}!=0{return Err("Another CodeSpace update is running.".into());}
    Ok(f)
}
fn same_file(a:&fs::Metadata,b:&fs::Metadata)->bool{
    a.dev()==b.dev()&&a.ino()==b.ino()&&a.len()==b.len()&&a.mtime()==b.mtime()&&a.mtime_nsec()==b.mtime_nsec()&&b.is_file()
}
fn replace_image(tmp:tempfile::NamedTempFile,path:&Path,original:&fs::Metadata,backup_dir:&Path)->Result<(),String>{
    let mut old=fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW|libc::O_NONBLOCK).open(path).map_err(|e|e.to_string())?;
    if !same_file(original,&old.metadata().map_err(|e|e.to_string())?){return Err("AppImage changed during update.".into());}
    // Copy rather than hard-link: config and Desktop may be on different filesystems.
    // The rollback image is deliberately non-executable and never put on Desktop.
    let mut backup=tempfile::Builder::new().prefix(".previous-").tempfile_in(backup_dir).map_err(|e|e.to_string())?;
    let n=std::io::copy(&mut (&mut old).take(original.len()+1),backup.as_file_mut()).map_err(|e|e.to_string())?;
    if n!=original.len()||!same_file(original,&old.metadata().map_err(|e|e.to_string())?){return Err("Original changed while backing up.".into());}
    backup.as_file().set_permissions(fs::Permissions::from_mode(0o600)).map_err(|e|e.to_string())?;
    backup.as_file().sync_all().map_err(|e|e.to_string())?;
    backup.persist(backup_dir.join("previous.AppImage")).map_err(|e|format!("Cannot save rollback copy: {e}"))?;
    fs::File::open(backup_dir).and_then(|f|f.sync_all()).map_err(|e|e.to_string())?;
    if !same_file(original,&fs::symlink_metadata(path).map_err(|e|e.to_string())?){return Err("AppImage changed before replacement.".into());}
    tmp.persist(path).map_err(|e|format!("Cannot replace AppImage: {e}"))?;
    let _=fs::File::open(path.parent().ok_or("Missing application directory")?).and_then(|f|f.sync_all());
    Ok(())
}
pub fn install(r:Release)->Result<String,String>{
    let current=version(env!("CARGO_PKG_VERSION")).ok_or("Invalid version")?;
    if !version(&r.version).is_some_and(|v|v>current)||!valid_digest(&r.digest)||r.size>MAX_IMAGE{return Err("Invalid update metadata.".into());}
    let backup_dir=update_dir()?;
    let _lock=lock_updates(&backup_dir)?;
    let path=image_path()?;
    if verify(&path,&r).is_ok(){return Ok(format!("Version {} is already installed. Restarting…",r.version));}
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
        replace_image(tmp,&path,&original,&backup_dir)?;
        Ok(format!("Version {} installed. Restarting…",r.version))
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
    #[test]fn replacement_keeps_one_original_path(){
        let root=tempfile::tempdir().unwrap();let desktop=root.path().join("desktop");let backup=root.path().join("private");
        fs::create_dir(&desktop).unwrap();fs::create_dir(&backup).unwrap();
        let path=desktop.join("CodeSpace.AppImage");fs::write(&path,b"old").unwrap();
        fs::write(backup.join("previous.AppImage"),b"older").unwrap();
        let original=fs::symlink_metadata(&path).unwrap();
        let mut next=tempfile::NamedTempFile::new_in(&desktop).unwrap();next.write_all(b"new").unwrap();
        replace_image(next,&path,&original,&backup).unwrap();
        assert_eq!(fs::read(&path).unwrap(),b"new");assert_eq!(fs::read(backup.join("previous.AppImage")).unwrap(),b"old");
        assert_eq!(fs::read_dir(&desktop).unwrap().count(),1);
        assert_eq!(fs::metadata(backup.join("previous.AppImage")).unwrap().mode()&0o777,0o600);
    }
    #[test]fn replacement_refuses_changed_original(){
        let root=tempfile::tempdir().unwrap();let p=root.path().join("app");fs::write(&p,b"old").unwrap();
        let original=fs::symlink_metadata(&p).unwrap();fs::write(&p,b"changed").unwrap();
        let mut next=tempfile::NamedTempFile::new_in(root.path()).unwrap();next.write_all(b"new").unwrap();
        assert!(replace_image(next,&p,&original,root.path()).is_err());assert_eq!(fs::read(&p).unwrap(),b"changed");
    }
    #[test]fn rejects_wrong_header(){assert!(!appimage_header(&[0;12]));}
    #[test]fn checksum_verification(){
        let mut f=tempfile::NamedTempFile::new().unwrap();
        let mut bytes=vec![0;2048];bytes[..4].copy_from_slice(b"\x7fELF");bytes[8..11].copy_from_slice(b"AI\x02");f.write_all(&bytes).unwrap();
        let mut r=Release{version:"1.0.0".into(),name:"CodeSpace-1.0.0-x86_64.AppImage".into(),size:2048,digest:format!("{:x}",Sha256::digest(&bytes))};
        assert!(verify(f.path(),&r).is_ok());r.digest="0".repeat(64);assert!(verify(f.path(),&r).is_err());
    }
}
