use std::{io::Read,process::{Command,Stdio},path::Path};
use crate::MAX_PROMPT;
pub fn normalize(s:&str)->String{s.replace("\r\n","\n").replace('\r',"\n")}
fn decode(bytes:Vec<u8>)->Result<String,String>{
    if bytes.len()>MAX_PROMPT{return Err("Text exceeds 512 KiB. The draft is unchanged.".into());}
    let s=String::from_utf8(bytes).map_err(|_|"Text must be UTF-8.")?;
    Ok(normalize(s.strip_prefix('\u{feff}').unwrap_or(&s)))
}
pub fn choose()->Result<Option<String>,String>{
    let result=match Command::new("kdialog").env_remove("LD_LIBRARY_PATH").args(["--getopenfilename",".","Text files (*.txt *.md *.markdown)"]).output(){
        Ok(o)=>o,Err(_)=>Command::new("zenity").env_remove("LD_LIBRARY_PATH").args(["--file-selection","--file-filter=Text | *.txt *.md *.markdown"]).output().map_err(|_|"No file picker is available.")?
    };
    if !result.status.success(){return Ok(None);}
    let path=String::from_utf8(result.stdout).map_err(|_|"Invalid filename.")?;
    let path=path.trim_end_matches(['\r','\n']);
    if path.is_empty(){return Ok(None);}
    let bytes=crate::storage::read_bounded(Path::new(path),MAX_PROMPT).map_err(|e|format!("Cannot read text file: {e}"))?;
    decode(bytes).map(Some)
}
// Only called in response to an explicit paste gesture, never polling the clipboard.
pub fn desktop_clipboard()->Result<Option<String>,String>{
    let wayland=std::env::var_os("WAYLAND_DISPLAY").is_some();
    let (program,args):(&str,&[&str])=if wayland{("wl-paste",&["--no-newline","--type","text"])}else{("xclip",&["-selection","clipboard","-o"])};
    let mut child=Command::new("timeout").env_remove("LD_LIBRARY_PATH").args(["--kill-after=1s","3s",program]).args(args).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|_|"Clipboard unavailable. Use Load text to select a UTF-8 file.")?;
    let mut bytes=Vec::new();
    let read=child.stdout.take().ok_or("Clipboard unavailable.")?.take(MAX_PROMPT as u64+1).read_to_end(&mut bytes);
    if bytes.len()>MAX_PROMPT{let _=child.kill();}
    let status=child.wait().map_err(|_|"Clipboard unavailable.")?;
    read.map_err(|_|"Clipboard read failed.")?;
    if bytes.len()>MAX_PROMPT{return Err("Clipboard exceeds 512 KiB. The draft is unchanged.".into());}
    if !status.success()||bytes.is_empty(){return Ok(None);}
    decode(bytes).map(Some)
}
#[cfg(test)]mod tests{use super::*;
    #[test]fn keeps_markdown_and_unicode(){let s="# Етап 1\r\n\r\n- Перевірка\r\n  - Код";assert_eq!(decode(s.as_bytes().to_vec()).unwrap(),"# Етап 1\n\n- Перевірка\n  - Код");}
    #[test]fn rejects_large_input(){assert!(decode(vec![b'x';MAX_PROMPT+1]).is_err());}
}
