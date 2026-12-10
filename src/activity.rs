//! User-visible activity derived from app-server events, not private model reasoning.
use serde_json::Value;
use std::time::Instant;
#[derive(Debug,Clone)]
pub struct Entry{pub id:String,pub title:String,pub detail:String,pub state:String,pub elapsed:Option<i64>}
#[derive(Default)]
pub struct Activity{pub entries:Vec<Entry>,pub plan:Vec<(String,String)>,pub explanation:String,pub started:Option<Instant>,pub outcome:String,pub expanded:bool}
fn clean(s:&str,n:usize)->String{s.chars().filter(|c|!c.is_control()||*c=='\n'||*c=='\t').take(n).collect()}
fn get(v:&Value,k:&str)->String{clean(v[k].as_str().unwrap_or(""),800)}
impl Activity{
    pub fn begin(&mut self){self.entries.clear();self.plan.clear();self.explanation.clear();self.started=Some(Instant::now());self.outcome="Waiting for Codex".into();}
    pub fn finish(&mut self,status:&str){self.started=None;self.outcome=clean(status,100);for e in &mut self.entries{if e.state=="running"{e.state="ended".into();}}}
    pub fn item(&mut self,v:&Value,done:bool){
        let id=get(v,"id");if id.is_empty(){return;}
        let (title,detail)=match v["type"].as_str(){
            Some("commandExecution")=>("Command",get(v,"command")),
            Some("fileChange")=>("File changes",v["changes"].as_array().map(|a|a.iter().take(12).map(|p|get(p,"path")).collect::<Vec<_>>().join("\n")).unwrap_or_default()),
            Some("mcpToolCall")=>("MCP tool",format!("{} / {}",get(v,"server"),get(v,"tool"))),
            Some("dynamicToolCall")=>("Tool",get(v,"tool")),
            Some("webSearch")=>("Web search",get(v,"query")),
            Some("plan")=>("Plan",get(v,"text")),
            Some("contextCompaction")=>("Context compaction",String::new()),
            Some("collabAgentToolCall")=>("Agent tool",get(v,"tool")),
            Some("subAgentActivity")=>("Subagent activity",String::new()),
            Some("agentMessage")=>{if !done{self.outcome="Writing response".into();}return;},
            Some("reasoning")=>{if !done{self.outcome="Processing".into();}return;},
            _=>return
        };
        let state=if !done{"running".into()}else if let Some(s)=v["status"].as_str(){clean(s,40)}else{"completed".into()};
        let elapsed=v["durationMs"].as_i64().filter(|n|*n>=0);
        let detail=if let Some(code)=v["exitCode"].as_i64(){format!("{detail}\nExit code: {code}")}else{detail};
        let entry=Entry{id:id.clone(),title:title.into(),detail,state,elapsed};
        if let Some(e)=self.entries.iter_mut().find(|e|e.id==id){*e=entry;}else{self.entries.push(entry);if self.entries.len()>100{self.entries.remove(0);}}
        if !done{self.outcome=format!("{title} in progress");}
        else if !self.entries.iter().any(|e|e.state=="running"){self.outcome="Processing".into();}
    }
    pub fn update_plan(&mut self,v:&Value){
        self.explanation=get(v,"explanation");
        self.plan=v["plan"].as_array().map(|a|a.iter().take(30).map(|s|(get(s,"step"),get(s,"status"))).filter(|(s,_)|!s.is_empty()).collect()).unwrap_or_default();
    }
    pub fn progress(&mut self,id:&str,message:&str){if let Some(e)=self.entries.iter_mut().find(|e|e.id==id){e.detail=clean(message,800);}}
    pub fn history(&mut self,turns:&Value,reverse:bool){
        if let Some(a)=turns.as_array(){let iter:Box<dyn Iterator<Item=&Value>>=if reverse{Box::new(a.iter().rev())}else{Box::new(a.iter())};for t in iter{if let Some(items)=t["items"].as_array(){for item in items{self.item(item,true);}}}}
        self.started=None;self.outcome="Previous activity".into();
    }
}
#[cfg(test)]mod tests{use super::*;use serde_json::json;
#[test]fn real_event_updates_same_row(){let mut a=Activity::default();a.begin();a.item(&json!({"id":"x","type":"commandExecution","command":"cargo check","status":"inProgress"}),false);assert_eq!(a.entries[0].state,"running");a.item(&json!({"id":"x","type":"commandExecution","command":"cargo check","status":"completed","exitCode":0,"durationMs":25}),true);assert_eq!(a.entries.len(),1);assert_eq!(a.entries[0].elapsed,Some(25));assert!(a.entries[0].detail.contains("Exit code: 0"));}
#[test]fn reasoning_not_exposed(){let mut a=Activity::default();a.item(&json!({"id":"x","type":"reasoning","content":["private"],"summary":["private"]}),false);assert!(a.entries.is_empty());assert_eq!(a.outcome,"Processing");}
#[test]fn plan_only_server_data(){let mut a=Activity::default();a.update_plan(&json!({"plan":[{"step":"Check files","status":"inProgress"}]}));assert_eq!(a.plan[0],("Check files".into(),"inProgress".into()));}
}
