use serde_json::{Value,json};
#[derive(Debug,Clone)]
pub struct Bubble{pub id:String,pub user:bool,pub text:String}
#[derive(Default)]
pub struct Conversation{pub items:Vec<Bubble>,pub dirty:bool}
const MAX_BYTES:usize=2*1024*1024;
impl Conversation{
    pub fn clear(&mut self){self.items.clear();self.dirty=true;}
    fn trim(&mut self){let mut bytes=self.items.iter().map(|x|x.text.len()).sum::<usize>();while self.items.len()>400||bytes>MAX_BYTES{if self.items.len()<=1{break;}bytes-=self.items.remove(0).text.len();}}
    pub fn put(&mut self,id:String,user:bool,text:String){
        if text.is_empty(){return;}
        let mut text=text;if text.len()>MAX_BYTES{let mut n=MAX_BYTES;while !text.is_char_boundary(n){n-=1;}text.truncate(n);}
        if !id.is_empty(){if let Some(x)=self.items.iter_mut().find(|x|x.id==id&&x.user==user){x.text=text;self.trim();self.dirty=true;return;}}
        if user&&!id.is_empty()&&!id.starts_with("pending-"){if let Some(x)=self.items.iter_mut().rev().find(|x|x.user&&x.id.starts_with("pending-")&&x.text==text){x.id=id;self.dirty=true;return;}}
        self.items.push(Bubble{id,user,text});self.trim();self.dirty=true;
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
    pub fn turns(&mut self,turns:&Value,reverse:bool){if let Some(ts)=turns.as_array(){let iter:Box<dyn Iterator<Item=&Value>>=if reverse{Box::new(ts.iter().rev())}else{Box::new(ts.iter())};for t in iter{if let Some(items)=t["items"].as_array(){for item in items{self.item(item);}}}}}
    pub fn copy(&self)->String{self.items.iter().map(|x|format!("{}\n{}\n\n",if x.user{"You"}else{"Codex"},x.text)).collect()}
    pub fn reject_pending(&mut self){if let Some(i)=self.items.iter().rposition(|x|x.user&&x.id.starts_with("pending-")){self.items.remove(i);self.dirty=true;}}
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
#[test]fn catalog_respects_policy(){let p=Plugin::parse(&json!({"marketplaces":[{"name":"official","plugins":[{"id":"test@official","name":"test","installed":false,"source":{"type":"remote"},"availability":"DISABLED_BY_ADMIN","installPolicy":"AVAILABLE"}]}]}));assert!(!p[0].installable);}
}
