//! Local chat library. Import is a user-selected snapshot, not cloud synchronization.
use crate::gpt::{ChatMessage,Registration};
use serde::{Serialize,Deserialize};
use serde_json::Value;
use sha2::{Digest,Sha256};
use std::{path::{Path,PathBuf},collections::HashSet};
const MAX_FILE:usize=32*1024*1024;
const MAX_IMPORT:usize=64*1024*1024;
const MAX_CHATS:usize=2000;
const MAX_CHAT:usize=120_000;
#[derive(Debug,Clone,Serialize,Deserialize)]
pub struct Chat {pub id:String,pub title:String,pub imported:bool,pub messages:Vec<ChatMessage>,#[serde(default)]pub truncated:bool}
fn owner(reg:&Registration)->String{
    let mut h=Sha256::new();h.update(b"codespace-gpt-library-v1\0");h.update(reg.client_id.as_bytes());h.update(b"\0");h.update(reg.subject.as_bytes());format!("{:x}",h.finalize())
}
fn path(reg:&Registration)->Result<PathBuf,String>{
    let file=crate::settings::file().ok_or("No settings directory")?;
    Ok(file.parent().ok_or("No settings directory")?.join(format!("gpt-history-{}.json",owner(reg))))
}
#[derive(Serialize,Deserialize)]
struct Disk {owner:String,chats:Vec<Chat>}
fn clean_title(s:&str)->String{let t=s.chars().filter(|c|!c.is_control()).take(100).collect::<String>();if t.trim().is_empty(){"Untitled chat".into()}else{t}}
fn valid_id(s:&str)->bool{!s.is_empty()&&s.len()<=200&&s.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-'||b==b'_')}
pub fn load(reg:&Registration)->Result<Vec<Chat>,String>{
    let p=path(reg)?;
    let bytes=match crate::storage::read_bounded(&p,MAX_FILE){Ok(b)=>b,Err(e) if e.kind()==std::io::ErrorKind::NotFound=>return Ok(vec![]),Err(e)=>return Err(format!("Cannot read local history: {e}"))};
    let data:Disk=serde_json::from_slice(&bytes).map_err(|_|"Invalid local chat library")?;
    if data.owner!=owner(reg)||data.chats.len()>MAX_CHATS{return Err("Invalid account history".into());}
    let mut ids=HashSet::new();
    if data.chats.iter().any(|c|!valid_id(&c.id)||!ids.insert(c.id.clone())||c.title.chars().count()>100||c.messages.len()>1000||c.messages.iter().any(|m|!m.valid())||c.messages.iter().map(|m|m.len()).sum::<usize>()>MAX_CHAT){return Err("Invalid chat library entries".into());}
    Ok(data.chats)
}
pub fn save(reg:&Registration,chats:&[Chat])->Result<(),String>{
    if chats.len()>MAX_CHATS{return Err("Local library limit reached (2000 chats).".into());}
    let data=serde_json::to_vec(&Disk{owner:owner(reg),chats:chats.to_vec()}).map_err(|_|"Cannot serialize local history")?;
    if data.len()>MAX_FILE{return Err("Local library exceeds 32 MiB; no changes saved.".into());}
    crate::storage::write_private(&path(reg)?,&data).map_err(|e|format!("Cannot save history: {e}"))
}
pub fn new_id()->String{format!("local-{}",uuid::Uuid::new_v4())}
pub fn local(id:String,messages:Vec<ChatMessage>)->Chat{
    let title=messages.iter().find_map(|m|m.user_text()).map(clean_title).unwrap_or_else(||"New chat".into());
    Chat{id,title,imported:false,messages,truncated:false}
}
pub fn upsert(chats:&mut Vec<Chat>,chat:Chat){
    chats.retain(|c|c.id!=chat.id);chats.insert(0,chat);
}
fn parse(v:&Value)->Option<Chat>{
    let id=v["id"].as_str().or_else(||v["conversation_id"].as_str())?;
    if !valid_id(id){return None;}
    let id=format!("browser-{id}");if !valid_id(&id){return None;}
    let nodes=v["mapping"].as_object()?;
    let mut node=v["current_node"].as_str()?;
    let mut visited=HashSet::new();let mut chain=vec![];let mut bytes=0;let mut truncated=false;
    // Follow only the selected branch; ignore hidden, tool and system messages.
    for _ in 0..10_000{
        if !visited.insert(node){return None;}
        let n=nodes.get(node)?;
        let msg=&n["message"];
        let role=msg["author"]["role"].as_str().unwrap_or("");
        let kind=msg["content"]["content_type"].as_str().unwrap_or("");
        if matches!(role,"user"|"assistant")&&matches!(kind,"text"|"multimodal_text")&&msg["metadata"]["is_visually_hidden_from_conversation"].as_bool()!=Some(true){
            if let Some(parts)=msg["content"]["parts"].as_array(){
                let mut content=String::new();
                for part in parts.iter().filter_map(Value::as_str){
                    if content.len()+part.len()+1>MAX_CHAT{truncated=true;break;}
                    if !content.is_empty(){content.push('\n');}content.push_str(part);
                }
                if !content.trim().is_empty(){
                    if bytes+content.len()>MAX_CHAT||chain.len()>=1000{truncated=true;break;}
                    bytes+=content.len();
                    chain.push(if role=="user"{ChatMessage::user(content)}else{ChatMessage::assistant(content)});
                }
            }
        }
        match n["parent"].as_str(){Some(parent) if !parent.is_empty()=>node=parent,_=>break}
    }
    if chain.is_empty(){return None;}
    chain.reverse();
    Some(Chat{id,title:clean_title(v["title"].as_str().unwrap_or("Untitled chat")),imported:true,messages:chain,truncated})
}
pub fn import(reg:&Registration,file:&Path,mut chats:Vec<Chat>)->Result<(Vec<Chat>,String),String>{
    let bytes=crate::storage::read_bounded(file,MAX_IMPORT).map_err(|e|format!("Cannot open JSON export: {e}"))?;
    let v:Value=serde_json::from_slice(&bytes).map_err(|_|"Choose the conversations.json file from your ChatGPT data export (not the ZIP).")?;
    let entries=v.as_array().ok_or("Expected a ChatGPT conversation JSON array.")?;
    if entries.len()>10_000{return Err("Too many conversations in one import. Use a smaller export file.".into());}
    let mut added=0;let mut skipped=0;let mut limited=0;
    for entry in entries{
        if let Some(chat)=parse(entry){if chat.truncated{limited+=1;}upsert(&mut chats,chat);added+=1;}else{skipped+=1;}
    }
    if added==0{return Err("No supported text conversations found. Existing library was not changed.".into());}
    save(reg,&chats)?;
    Ok((chats,format!("Imported/updated {added} snapshots; {skipped} unsupported, {limited} shortened. Local only.")))
}
pub fn choose()->Result<Option<String>,String>{
    let mut kde=std::process::Command::new("kdialog");kde.args(["--getopenfilename",".","JSON (*.json)"]);
    let out=match kde.output(){Ok(o)=>o,Err(_)=>std::process::Command::new("zenity").args(["--file-selection","--file-filter=JSON | *.json"]).output().map_err(|_|"No file picker; enter the file path manually.")?};
    if !out.status.success(){return Ok(None);}
    let p=String::from_utf8(out.stdout).map_err(|_|"Invalid file path")?.trim_end_matches(['\r','\n']).to_owned();Ok((!p.is_empty()).then_some(p))
}
#[cfg(test)]mod tests{
    use super::*;use serde_json::json;
    #[test]fn selected_branch_only(){
        let v=json!({"id":"abc","title":"Test","current_node":"a","mapping":{
            "root":{"parent":null,"message":null},
            "u":{"parent":"root","message":{"author":{"role":"user"},"content":{"content_type":"text","parts":["hello"]}}},
            "a":{"parent":"u","message":{"author":{"role":"assistant"},"content":{"content_type":"text","parts":["answer"]}}},
            "other":{"parent":"u","message":{"author":{"role":"assistant"},"content":{"content_type":"text","parts":["excluded"]}}}}});
        let c=parse(&v).unwrap();assert_eq!(c.messages.len(),2);assert!(c.imported);assert_eq!(c.messages[1].render(),"GPT\nanswer\n\n");
        let mut lib=vec![c.clone()];upsert(&mut lib,c);assert_eq!(lib.len(),1);
    }
    #[test]fn account_keys_differ(){let mut a=Registration{client_id:"one".into(),subject:"user-a".into(),email:"".into(),name:"".into()};let h=owner(&a);a.subject="user-b".into();assert_ne!(h,owner(&a));}
}
