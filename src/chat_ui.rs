use serde_json::{Value,json};
#[derive(Debug,Clone)]
pub struct Bubble{pub id:String,pub user:bool,pub text:String,pub turn:Option<String>}
#[derive(Default)]
pub struct Conversation{pub items:Vec<Bubble>,pub dirty:bool,turn:Option<String>}
const MAX_BYTES:usize=2*1024*1024;
impl Conversation{
    pub fn clear(&mut self){self.items.clear();self.turn=None;self.dirty=true;}
    pub fn set_turn(&mut self,id:Option<&str>){self.turn=id.filter(|s|!s.is_empty()).map(str::to_owned);}
    fn trim(&mut self){let mut bytes=self.items.iter().map(|x|x.text.len()).sum::<usize>();while self.items.len()>400||bytes>MAX_BYTES{if self.items.len()<=1{break;}bytes-=self.items.remove(0).text.len();}}
    pub fn put(&mut self,id:String,user:bool,text:String){
        if text.is_empty(){return;}
        let mut text=text;if text.len()>MAX_BYTES{let mut n=MAX_BYTES;while !text.is_char_boundary(n){n-=1;}text.truncate(n);}
        if !id.is_empty(){if let Some(x)=self.items.iter_mut().find(|x|x.id==id&&x.user==user){x.text=text;self.trim();self.dirty=true;return;}}
        if user&&!id.is_empty()&&!id.starts_with("pending-"){if let Some(x)=self.items.iter_mut().rev().find(|x|x.user&&x.id.starts_with("pending-")&&x.text==text){x.id=id;x.turn=self.turn.clone();self.dirty=true;return;}}
        self.items.push(Bubble{id,user,text,turn:self.turn.clone()});self.trim();self.dirty=true;
    }
    pub fn delta(&mut self,id:&str,delta:&str){if id.is_empty(){return;}if let Some(x)=self.items.iter_mut().find(|x|x.id==id&&!x.user){crate::append(&mut x.text,delta,MAX_BYTES);self.trim();self.dirty=true;}else{self.put(id.into(),false,delta.into());}}
    pub fn item(&mut self,item:&Value){
        let id=item["id"].as_str().unwrap_or("").to_owned();
        match item["type"].as_str(){
            Some("userMessage")=>{let value=item["content"].as_array().map(|a|a.iter().filter_map(|v|v["text"].as_str()).collect::<Vec<_>>().join("\n")).unwrap_or_default();self.put(id,true,value);}
            Some("agentMessage")=>{if let Some(value)=item["text"].as_str(){self.put(id,false,value.into());}}
            _=>{}
        }
    }
    pub fn turns(&mut self,turns:&Value,reverse:bool){if let Some(ts)=turns.as_array(){let iter:Box<dyn Iterator<Item=&Value>>=if reverse{Box::new(ts.iter().rev())}else{Box::new(ts.iter())};for t in iter{self.set_turn(t["id"].as_str());if let Some(items)=t["items"].as_array(){for item in items{self.item(item);}}}self.set_turn(None);}}
    /// Render adjacent assistant items belonging to the same turn as one growing message.
    /// Raw item IDs remain intact for streaming reconciliation and history replay.
    pub fn display_items(&self)->Vec<Bubble>{
        let mut out:Vec<Bubble>=Vec::new();
        for item in &self.items{
            if !item.user{
                if let Some(last)=out.last_mut().filter(|x|!x.user&&x.turn==item.turn){
                    last.text.push_str("\n\n");last.text.push_str(&item.text);continue;
                }
            }
            out.push(item.clone());
        }
        out
    }
    pub fn copy(&self)->String{self.display_items().iter().map(|x|format!("{}\n{}\n\n",if x.user{"You"}else{"Codex"},x.text)).collect()}
    pub fn reject_pending(&mut self){if let Some(i)=self.items.iter().rposition(|x|x.user&&x.id.starts_with("pending-")){self.items.remove(i);self.dirty=true;}}
}
/// Keep navigation labels on a single short line without changing stored chat titles.
pub fn short_title(s:&str,max:usize)->String{
    let line=s.lines().find(|l|!l.trim().is_empty()).unwrap_or("Untitled").trim().trim_start_matches('#').trim();
    let compact=line.split_whitespace().collect::<Vec<_>>().join(" ");
    let compact=if compact.is_empty(){"Untitled"}else{&compact};
    if compact.chars().count()>max{format!("{}…",compact.chars().take(max.saturating_sub(1)).collect::<String>())}else{compact.into()}
}
#[derive(Debug,Clone)]
pub struct Plugin{pub id:String,pub name:String,pub market:String,pub description:String,pub installed:bool,pub enabled:bool,pub installable:bool}
fn label(v:&Value,k:&str)->String{v[k].as_str().unwrap_or("").chars().filter(|c|!c.is_control()).take(240).collect()}
impl Plugin{
    pub fn parse(r:&Value)->Vec<Self>{
        let mut out=vec![];
        if let Some(markets)=r["marketplaces"].as_array(){for market in markets{if let Some(items)=market["plugins"].as_array(){for p in items{
            if out.len()>=300{break;}
            let id=label(p,"id");let name=label(p,"name");let market_name=label(market,"name");if id.is_empty()||name.is_empty()||market_name.is_empty(){continue;}
            let installed=p["installed"].as_bool()==Some(true);
            let available=matches!(p["availability"].as_str(),Some("AVAILABLE"|"ENABLED"));
            let installable=available&&p["installPolicy"].as_str()==Some("AVAILABLE")&&p["mustShowInstallationInterstitial"].as_bool()!=Some(true)&&p["source"]["type"].as_str()==Some("remote")&&market["path"].is_null();
            if !out.iter().any(|x:&Self|x.id==id){out.push(Self{id,name,market:market_name,description:label(&p["interface"],"shortDescription"),installed,enabled:p["enabled"].as_bool()==Some(true),installable});}
        }}}}out.sort_by(|a,b|b.installed.cmp(&a.installed).then(a.name.cmp(&b.name)));out
    }
    pub fn install_params(&self)->Value{json!({"remoteMarketplaceName":self.market,"pluginName":self.name,"installAttemptId":uuid::Uuid::new_v4().to_string()})}
}
#[cfg(test)]mod tests{use super::*;
#[test]fn streaming_and_history_keep_roles(){let mut c=Conversation::default();c.put("pending-1".into(),true,"Hello\nCodex\nworld".into());c.item(&json!({"type":"userMessage","id":"u","content":[{"text":"Hello\nCodex\nworld"}]}));c.delta("a","Hi");c.delta("a"," there");c.item(&json!({"type":"agentMessage","id":"a","text":"Hi there"}));assert_eq!(c.items.len(),2);assert!(c.items[0].user);assert!(!c.items[1].user);assert_eq!(c.items[1].text,"Hi there");}
#[test]fn one_reply_per_turn_during_streaming_and_replay(){
    let mut c=Conversation::default();c.set_turn(Some("t1"));
    c.put("u1".into(),true,"Start".into());
    c.delta("a1","Checking");c.item(&json!({"id":"a1","type":"agentMessage","text":"Checking files."}));
    c.delta("a2","Building");assert_eq!(c.display_items().len(),2);assert_eq!(c.display_items()[1].text,"Checking files.\n\nBuilding");
    c.item(&json!({"id":"a2","type":"agentMessage","text":"Building done."}));
    assert_eq!(c.display_items()[1].text,"Checking files.\n\nBuilding done.");
    c.set_turn(Some("t2"));c.put("u2".into(),true,"Next".into());c.delta("a3","Done");
    assert_eq!(c.display_items().len(),4);assert_eq!(c.display_items()[3].text,"Done");
    let mut h=Conversation::default();h.turns(&json!([{"id":"t1","items":[{"id":"u1","type":"userMessage","content":[{"text":"Start"}]},{"id":"a1","type":"agentMessage","text":"Checking files."},{"id":"a2","type":"agentMessage","text":"Building done."}]},{"id":"t2","items":[{"id":"u2","type":"userMessage","content":[{"text":"Next"}]},{"id":"a3","type":"agentMessage","text":"Done"}]}]),false);
    assert_eq!(c.copy(),h.copy());
}
#[test]fn navigation_title_is_compact(){assert_eq!(short_title("# SKOLOPENDRA — STAGE 1\n\nFull prompt",32),"SKOLOPENDRA — STAGE 1");assert_eq!(short_title("abcdefgh",5),"abcd…");}
#[test]fn catalog_respects_policy(){let p=Plugin::parse(&json!({"marketplaces":[{"name":"official","plugins":[{"id":"test@official","name":"test","installed":false,"source":{"type":"remote"},"availability":"DISABLED_BY_ADMIN","installPolicy":"AVAILABLE"}]}]}));assert!(!p[0].installable);}
}

pub fn scoped_path(path:&str,roots:&[String],cwd:Option<&str>)->bool{
    use std::path::{Path,Component};
    let p=Path::new(path);
    if path.is_empty()||path.len()>4096||path.chars().any(char::is_control)||p.components().any(|c|matches!(c,Component::ParentDir)){return false;}
    let full=if p.is_absolute(){p.to_path_buf()}else{let Some(cwd)=cwd else{return false;};Path::new(cwd).join(p)};
    if full.components().any(|c|matches!(c,Component::Normal(n) if n==".git"||n==".codex"||n==".ssh"||n==".gnupg")){return false;}
    // Inspect the nearest existing ancestor, including symlinks, before approving a new file.
    let mut existing=full.as_path();
    loop{match std::fs::symlink_metadata(existing){Ok(_)=>break,Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{let Some(parent)=existing.parent()else{return false;};existing=parent;},Err(_)=>return false,}}
    let Ok(resolved)=std::fs::canonicalize(existing)else{return false;};
    if resolved!=existing{return false;}
    roots.iter().any(|r|full.starts_with(r)&&resolved.starts_with(r)&&crate::projects::directory(r).as_deref()==Ok(r.as_str()))
}
pub fn scoped_changes(preview:&str,roots:&[String],cwd:Option<&str>)->bool{
    let Ok(v)=serde_json::from_str::<Value>(preview)else{return false;};
    let Some(changes)=v.as_array()else{return false;};
    !changes.is_empty()&&changes.iter().all(|c|{
        let Some(path)=c["path"].as_str()else{return false;};
        let kind=c["kind"]["type"].as_str();
        scoped_path(path,roots,cwd)&&matches!(kind,Some("add"|"update"|"delete"))&&
        (c["kind"]["move_path"].is_null()||c["kind"]["move_path"].as_str().is_some_and(|p|scoped_path(p,roots,cwd)))&&
        (c["kind"]["movePath"].is_null()||c["kind"]["movePath"].as_str().is_some_and(|p|scoped_path(p,roots,cwd)))
    })
}
pub fn scoped_grant(v:&Value,roots:&[String])->Option<Value>{
    if !crate::projects::write_safe(roots)||!v["network"].is_null(){return None;}
    let object=v.as_object()?;
    if object.keys().any(|k|!matches!(k.as_str(),"network"|"fileSystem")){return None;}
    let fs=v["fileSystem"].as_object()?;
    if fs.keys().any(|k|!matches!(k.as_str(),"read"|"write"|"entries"|"globScanMaxDepth"))||!v["fileSystem"]["globScanMaxDepth"].is_null(){return None;}
    let valid=|p:&Value|p.as_str().is_some_and(|s|std::path::Path::new(s).is_absolute()&&scoped_path(s,roots,None));
    let mut count=0usize;
    for key in ["read","write"]{if !v["fileSystem"][key].is_null(){let a=v["fileSystem"][key].as_array()?;if !a.iter().all(&valid){return None;}count+=a.len();}}
    if !v["fileSystem"]["entries"].is_null(){let a=v["fileSystem"]["entries"].as_array()?;for e in a{
        if !matches!(e["access"].as_str(),Some("read"|"write"))||e["path"]["type"].as_str()!=Some("path")||!valid(&e["path"]["path"]){return None;}
    }count+=a.len();}
    if count==0||count>32{return None;}Some(json!({"fileSystem":v["fileSystem"]}))
}
#[cfg(test)]mod scope_tests{use super::*;
#[test]fn refuses_parent_and_external_paths(){let dir=tempfile::tempdir().unwrap();let root=dir.path().to_string_lossy().into_owned();let roots=vec![root.clone()];assert!(scoped_path("new.rs",&roots,Some(&root)));assert!(!scoped_path("../escape",&roots,Some(&root)));assert!(!scoped_path("/etc/passwd",&roots,Some(&root)));assert!(!scoped_path(".git/config",&roots,Some(&root)));std::os::unix::fs::symlink("/etc",dir.path().join("escape")).unwrap();assert!(!scoped_path("escape/passwd",&roots,Some(&root)));}
}
