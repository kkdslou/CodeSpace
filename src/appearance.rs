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
    match name {"Black"=>Color::from_rgb8(10,10,12),"Gray"=>Color::from_rgb8(56,58,62),"Mist"=>Color::from_rgb8(233,237,243),"Ivory"=>Color::from_rgb8(249,244,235),
        "Graphite"=>Color::from_rgb8(27,30,36),_=>Color::from_rgb8(248,249,251)}
}
pub fn hex_string(c:Color)->String{
    format!("#{:02X}{:02X}{:02X}",(c.r.clamp(0.0,1.0)*255.0).round() as u8,(c.g.clamp(0.0,1.0)*255.0).round() as u8,(c.b.clamp(0.0,1.0)*255.0).round() as u8)
}
pub fn hsv(c:Color)->[f32;3]{
    let max=c.r.max(c.g).max(c.b);let min=c.r.min(c.g).min(c.b);let d=max-min;
    let h=if d<0.00001{0.0}else if max==c.r{60.0*((c.g-c.b)/d).rem_euclid(6.0)}else if max==c.g{60.0*((c.b-c.r)/d+2.0)}else{60.0*((c.r-c.g)/d+4.0)};
    [h,if max>0.0{d/max}else{0.0},max]
}
pub fn from_hsv([h,s,v]:[f32;3])->Color{
    let h=h.rem_euclid(360.0)/60.0;let s=s.clamp(0.0,1.0);let v=v.clamp(0.0,1.0);
    let c=v*s;let x=c*(1.0-(h.rem_euclid(2.0)-1.0).abs());let m=v-c;
    let (r,g,b)=match h as u8{0=>(c,x,0.0),1=>(x,c,0.0),2=>(0.0,c,x),3=>(0.0,x,c),4=>(x,0.0,c),_=>(c,0.0,x)};
    Color::from_rgb(r+m,g+m,b+m)
}
pub fn luminance(c:Color)->f32{
    fn linear(x:f32)->f32{if x<=0.04045{x/12.92}else{((x+0.055)/1.055).powf(2.4)}}
    0.2126*linear(c.r)+0.7152*linear(c.g)+0.0722*linear(c.b)
}
pub fn contrast_text(c:Color)->Color{
    if luminance(c)>0.179{Color::BLACK}else{Color::WHITE}
}
pub fn surface(name:&str)->Color{
    let c=base(name);
    if dark(name){Color::from_rgb(c.r+(1.0-c.r)*0.065,c.g+(1.0-c.g)*0.065,c.b+(1.0-c.b)*0.065)}else{Color::from_rgb(c.r+(1.0-c.r)*0.75,c.g+(1.0-c.g)*0.75,c.b+(1.0-c.b)*0.75)}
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
    #[test]fn hsv_round_trip(){for s in ["#CC2335","#000000","#FFFFFF","#007AFF","#36383E"]{let c=hex(s).unwrap();assert_eq!(hex_string(from_hsv(hsv(c))),s);}}
    #[test]fn themes_have_distinct_surfaces(){assert!(dark("Black")&&dark("Gray"));assert_ne!(surface("Black"),surface("Gray"));assert_eq!(contrast_text(Color::WHITE),Color::BLACK);assert_eq!(contrast_text(Color::BLACK),Color::WHITE);}
    #[test]fn red_is_default(){assert_eq!(accent("Red"),accent("unknown"));}
    #[test]fn hex_validation(){assert!(hex("#FF0010").is_some());assert!(hex("#xyzxyz").is_none());assert!(hex("123456").is_none());assert!(dark("#000000"));assert!(!dark("#FFFFFF"));}
    #[test]fn invalid_image_rejected(){assert!(decode(Path::new("/nonexistent/codespace-image")).is_err());}
}
