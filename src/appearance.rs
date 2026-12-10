use iced::{Color, Theme, theme::Palette, widget::image::Handle};
use std::{fs, io::{Cursor, Write}, path::{Path, PathBuf}, process::Command, os::unix::fs::OpenOptionsExt};
use image::io::Reader;

pub fn hex(s:&str)->Option<Color>{
    let s=s.strip_prefix('#')?;
    if s.len()!=6||!s.bytes().all(|b|b.is_ascii_hexdigit()){return None;}
    let n=u32::from_str_radix(s,16).ok()?;
    Some(Color::from_rgb8((n>>16) as u8,(n>>8) as u8,n as u8))
}
pub fn dark(name:&str)->bool{
    let c=base(name);
    0.2126*c.r+0.7152*c.g+0.0722*c.b<0.48
}
pub fn accent(name:&str)->Color {
    if let Some(c)=hex(name){return c;}
    match name {"Blue"=>Color::from_rgb8(37,99,235),"Purple"=>Color::from_rgb8(124,58,237),
        "Green"=>Color::from_rgb8(5,122,85),"Orange"=>Color::from_rgb8(194,87,12),
        "Silver"=>Color::from_rgb8(82,87,98),_=>Color::from_rgb8(204,35,53)}
}
pub fn base(name:&str)->Color {
    if let Some(c)=hex(name){return c;}
    match name {"Mist"=>Color::from_rgb8(233,237,243),"Ivory"=>Color::from_rgb8(249,244,235),
        "Graphite"=>Color::from_rgb8(27,30,36),_=>Color::from_rgb8(248,249,251)}
}
pub fn theme(s:&crate::settings::Settings)->Theme {
    let dark=dark(&s.background);
    Theme::custom("CodeSpace".into(),Palette{background:base(&s.background),text:if dark {Color::from_rgb8(241,243,248)}else{Color::from_rgb8(29,33,41)},
        primary:accent(&s.accent),success:Color::from_rgb8(5,122,85),danger:Color::from_rgb8(190,32,45)})
}
fn target()->Result<PathBuf,String> {
    crate::settings::file().map(|p|p.with_file_name("background.png")).ok_or("Config home unavailable".into())
}
fn decode(path:&Path)->Result<image::DynamicImage,String>{
    let f=fs::File::open(path).map_err(|e|e.to_string())?;
    if f.metadata().map_err(|e|e.to_string())?.len()>32*1024*1024{return Err("Image exceeds 32 MB.".into());}
    use std::io::Read;
    let mut data=Vec::new(); f.take(32*1024*1024+1).read_to_end(&mut data).map_err(|e|e.to_string())?;
    if data.len()>32*1024*1024{return Err("Image exceeds 32 MB.".into());}
    let reader=||Reader::new(Cursor::new(&data)).with_guessed_format().map_err(|e|e.to_string());
    let (w,h)=reader()?.into_dimensions().map_err(|e|e.to_string())?;
    if w==0||h==0||w>8192||h>8192||u64::from(w)*u64::from(h)>30_000_000{return Err("Image dimensions exceed the supported limit.".into());}
    reader()?.decode().map_err(|e|e.to_string())
}
pub fn import(path:&Path)->Result<(),String>{
    let image=decode(path)?.resize(1920,1080,image::imageops::FilterType::Triangle);
    let path=target()?;
    fs::create_dir_all(path.parent().ok_or("Invalid config path")?).map_err(|e|e.to_string())?;
    let mut bytes=Cursor::new(Vec::new());
    image.write_to(&mut bytes,image::ImageOutputFormat::Png).map_err(|e|e.to_string())?;
    let tmp=path.with_extension(format!("{}.tmp",std::process::id()));
    let mut f=fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp).map_err(|e|e.to_string())?;
    let result=(||{f.write_all(&bytes.into_inner())?;f.sync_all()?;fs::rename(&tmp,&path)})();
    if result.is_err(){let _=fs::remove_file(tmp);}
    result.map_err(|e|e.to_string())
}
pub fn render(blur:f32,dim:f32)->Result<Handle,String>{
    let src=decode(&target()?)?;
    let mut pixels=if blur>0.1 {src.blur(blur).to_rgba8()}else{src.to_rgba8()};
    let factor=1.0-dim.clamp(0.0,0.8);
    for p in pixels.pixels_mut(){for c in &mut p.0[..3]{*c=(f32::from(*c)*factor).round() as u8;}}
    let (w,h)=pixels.dimensions();
    Ok(Handle::from_rgba(w,h,pixels.into_raw()))
}
pub fn remove()->Result<(),String>{match fs::remove_file(target()?){Ok(())=>Ok(()),Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(()),Err(e)=>Err(e.to_string())}}
pub fn choose(folder:bool)->Result<Option<String>,String>{
    let mut kde=Command::new("kdialog");
    if folder{kde.args(["--getexistingdirectory","."]);}else{kde.args(["--getopenfilename",".","Images (*.png *.jpg *.jpeg *.webp)"]);}
    let result=match kde.output(){Ok(v)=>v,Err(_)=>{
        let mut gtk=Command::new("zenity");gtk.arg("--file-selection");if folder{gtk.arg("--directory");}
        gtk.output().map_err(|_|"No file picker available. Enter a path manually.".to_owned())?
    }};
    if !result.status.success(){return Ok(None);}
    let path=String::from_utf8(result.stdout).map_err(|e|e.to_string())?.trim_end_matches(['\r','\n']).to_owned();
    if path.is_empty(){Ok(None)}else{Ok(Some(path))}
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn red_is_default(){assert_eq!(accent("Red"),accent("unknown"));}
    #[test]fn hex_validation(){assert!(hex("#FF0010").is_some());assert!(hex("#xyzxyz").is_none());assert!(hex("123456").is_none());assert!(dark("#000000"));assert!(!dark("#FFFFFF"));}
    #[test]fn invalid_image_rejected(){assert!(decode(Path::new("/nonexistent/codespace-image")).is_err());}
}
