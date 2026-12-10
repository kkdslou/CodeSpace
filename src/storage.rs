use std::{fs,io::{self,Read,Write},path::Path,os::unix::fs::{OpenOptionsExt,PermissionsExt},sync::atomic::{AtomicU64,Ordering}};
static NEXT:AtomicU64=AtomicU64::new(0);
pub fn read_bounded(path:&Path,max:usize)->io::Result<Vec<u8>>{
    let f=fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW|libc::O_NONBLOCK).open(path)?;
    let meta=f.metadata()?;
    if !meta.is_file()||meta.len()>max as u64{return Err(io::Error::new(io::ErrorKind::InvalidData,"Unsupported file or size"));}
    let mut out=Vec::new();f.take(max as u64+1).read_to_end(&mut out)?;
    if out.len()>max{return Err(io::Error::new(io::ErrorKind::InvalidData,"File exceeds size limit"));}
    Ok(out)
}
pub fn write_private(path:&Path,bytes:&[u8])->io::Result<()>{
    let dir=path.parent().ok_or_else(||io::Error::new(io::ErrorKind::InvalidInput,"Missing parent directory"))?;
    fs::create_dir_all(dir)?;
    if !fs::symlink_metadata(dir)?.is_dir(){return Err(io::Error::new(io::ErrorKind::InvalidInput,"Invalid settings directory"));}
    fs::set_permissions(dir,fs::Permissions::from_mode(0o700))?;
    let tmp=dir.join(format!(".codespace-{}-{}.tmp",std::process::id(),NEXT.fetch_add(1,Ordering::Relaxed)));
    let mut f=fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
    let result=(||{f.write_all(bytes)?;f.sync_all()?;fs::rename(&tmp,path)?;fs::File::open(dir)?.sync_all()})();
    if result.is_err(){let _=fs::remove_file(tmp);}
    result
}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn rejects_devices(){assert!(read_bounded(Path::new("/dev/zero"),32).is_err());}
    #[test]fn private_round_trip(){let d=std::env::temp_dir().join(format!("codespace-test-{}-{}",std::process::id(),NEXT.fetch_add(1,Ordering::Relaxed)));fs::create_dir(&d).unwrap();let p=d.join("settings");write_private(&p,b"test").unwrap();assert_eq!(read_bounded(&p,4).unwrap(),b"test");assert!(read_bounded(&p,3).is_err());assert_eq!(fs::metadata(&p).unwrap().permissions().mode()&0o777,0o600);std::os::unix::fs::symlink(&p,d.join("link")).unwrap();assert!(read_bounded(&d.join("link"),4).is_err());fs::remove_dir_all(d).unwrap();}
}
