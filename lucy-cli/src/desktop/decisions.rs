//! Reviewed summaries point back to immutable visible turns. A newer timestamp alone
//! never resolves two different decisions, and a summary is not user authorization.
use super::{Result, err, string};
use crate::store::{Record, Store, conversation_origin, rank};
use crate::task_model::{self, History};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub(super) fn workspace(active: &Path, requested: Option<&str>) -> Result<PathBuf> {
    let dir = match requested {
        Some(path) => super::actions::path(active, path, true)?,
        None => active.to_path_buf(),
    }
    .canonicalize()
    .map_err(err)?;
    if !dir.is_dir() {
        return Err("handoff workspace must be an accessible directory".into());
    }
    Ok(dir)
}

#[derive(Serialize, Deserialize)]
pub(super) struct Decision {
    topic: String,
    workspace: String,
    task: Option<String>,
    citations: Vec<String>,
    supersedes: Vec<String>,
}

fn topic_key(topic: &str) -> String {
    topic
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn references(req: &Value, key: &str) -> Result<Vec<String>> {
    let values: Vec<String> =
        serde_json::from_value(req.get(key).cloned().unwrap_or_else(|| json!([]))).map_err(err)?;
    if values.len() > 16
        || values.iter().any(|v| !task_model::bounded(v))
        || values.iter().collect::<BTreeSet<_>>().len() != values.len()
    {
        return Err(format!("invalid {key} references"));
    }
    Ok(values)
}

fn original(store: &Store, origin: &str, id: &str) -> Result<Value> {
    store
        .get(origin, id)?
        .filter(|r| {
            r.payload["private"] == true
                && r.payload["role"] == "user"
                && r.payload["channel"] == "user"
                && r.payload["timestamp"].is_string()
                && conversation_origin(&r.payload).is_ok_and(|o| o == origin)
        })
        .map(|r| r.payload)
        .ok_or_else(|| "original user message unavailable in this session".into())
}

fn bound(record: &Record, source: &str, scope: &str) -> bool {
    record.payload["source"] == source
        && record.payload["private"] == true
        && record.payload["role"] == "assistant"
        && record.payload["channel"] == "summary"
        && record.payload["decision"]["workspace"] == scope
        && conversation_origin(&record.payload).is_ok_and(|origin| origin == record.origin)
}

pub(super) fn record(
    store: &Store,
    active: &Path,
    dir: &Path,
    req: &Value,
    id: &str,
) -> Result<Value> {
    let source = string(req, "source")?;
    let session = string(req, "session")?;
    let origin = conversation_origin(req)?;
    let topic = string(req, "topic")?.trim();
    if topic.is_empty() || topic.len() > 512 || req["channel"] != "summary" {
        return Err("a decision needs --channel summary and a bounded topic".into());
    }
    let citations = references(req, "citations")?;
    let supersedes = references(req, "supersedes")?;
    if citations.is_empty() {
        return Err("cite at least one original user message".into());
    }
    let scope = task_model::workspace_digest(dir)?;
    let active_scope = task_model::workspace_digest(active)?;
    for reference in &citations {
        let msg = original(store, &origin, reference)?;
        if msg["workspace"]
            .as_str()
            .is_some_and(|w| w != scope && w != active_scope)
        {
            return Err("citation belongs to another workspace".into());
        }
    }
    let task = req
        .get("task")
        .map(|v| v.as_str().ok_or("invalid task reference"))
        .transpose()?;
    if let Some(task) = task {
        task_model::handoff::scoped(&History::read(store)?, task, dir, source)?;
    }
    if !supersedes.is_empty() {
        let records = store.all()?;
        for reference in &supersedes {
            if reference == id
                || !records.iter().any(|r| {
                    bound(r, source, &scope)
                        && r.payload["id"] == *reference
                        && r.payload["decision"]["task"].as_str() == task
                        && r.payload["decision"]["topic"]
                            .as_str()
                            .is_some_and(|s| topic_key(s) == topic_key(topic))
                })
            {
                return Err("correction must reference an existing decision on this topic in this workspace".into());
            }
        }
    }
    let decision = Decision {
        topic: topic.into(),
        workspace: scope,
        task: task.map(str::to_owned),
        citations,
        supersedes,
    };
    store.message(
        json!({"source":source,"session":session,"id":id,"role":"assistant","channel":"summary",
        "kind":"decision","text":string(req,"text")?,"decision":decision}),
    )
}

pub(super) fn recall(
    store: &Store,
    dir: &Path,
    req: &Value,
    allow_unscoped_legacy: bool,
) -> Result<Value> {
    let source = string(req, "source")?;
    let scope = task_model::workspace_digest(dir)?;
    let query = string(req, "query")?;
    let origin = conversation_origin(req)?;
    let task = req
        .get("task")
        .map(|v| v.as_str().ok_or("invalid task reference"))
        .transpose()?;
    if !(task_model::bounded(query) || query.is_empty() && task.is_some()) {
        return Err("decision recall needs a topic or task".into());
    }
    if let Some(t) = task {
        task_model::handoff::scoped(&History::read(store)?, t, dir, source)?;
    }
    let mut groups: BTreeMap<String, Vec<Record>> = BTreeMap::new();
    let mut legacy = Vec::new();
    for r in store.all()? {
        if bound(&r, source, &scope) && task.is_none_or(|t| r.payload["decision"]["task"] == t) {
            if let Some(topic) = r.payload["decision"]["topic"].as_str() {
                groups.entry(topic_key(topic)).or_default().push(r);
            }
        } else if task.is_none()
            && r.payload["private"] == true
            && r.payload["source"] == source
            && conversation_origin(&r.payload).is_ok_and(|o| o == r.origin)
            && r.payload["role"] == "assistant"
            && r.payload["channel"] == "summary"
            && r.payload.get("decision").is_none()
            && r.payload["workspace"]
                .as_str()
                .map_or(allow_unscoped_legacy && r.origin == origin, |w| w == scope)
        {
            legacy.push(r);
        }
    }
    let mut matches = Vec::new();
    let mut texts = Vec::new();
    for (topic, rows) in groups {
        let mut superseded = BTreeSet::new();
        for r in &rows {
            let dec: Decision =
                serde_json::from_value(r.payload["decision"].clone()).map_err(err)?;
            superseded.extend(dec.supersedes);
        }
        let mut accounts = vec![];
        let mut search = topic.clone();
        for r in rows {
            search.push(' ');
            search.push_str(r.payload["text"].as_str().unwrap_or(""));
            if superseded.contains(r.payload["id"].as_str().unwrap_or("")) {
                continue;
            }
            let d: Decision = serde_json::from_value(r.payload["decision"].clone()).map_err(err)?;
            let mut citations = vec![];
            for id in d.citations {
                let item = match original(store, &r.origin, &id) {
                    Ok(v) => {
                        json!({"origin":r.origin,"id":id,"wording":v["text"],"timestamp":v["timestamp"]})
                    }
                    Err(_) => json!({"origin":r.origin,"id":id,"status":"original_unavailable"}),
                };
                if let Some(words) = item["wording"].as_str() {
                    search.push(' ');
                    search.push_str(words);
                }
                citations.push(item);
            }
            accounts.push(
                json!({"id":r.payload["id"],"origin":r.origin,"summary":r.payload["text"],
                "task":d.task,"supersedes":d.supersedes,"citations":citations}),
            );
        }
        let result = if accounts.len() > 1 {
            json!({"topic":topic,"status":"unresolved_accounts","selected_account":null,
                "finding":"Multiple current accounts remain. No recorded correction establishes a single decision.",
                "accounts":accounts})
        } else {
            json!({"topic":topic,"status":"reviewed","selected_account":accounts.first().map(|a|&a["id"]),"accounts":accounts})
        };
        texts.push(search);
        matches.push(result);
    }
    let ranked = rank(query, &texts.iter().map(String::as_str).collect::<Vec<_>>());
    let mut ordered: Vec<_> = if query.is_empty() {
        (0..matches.len()).collect()
    } else {
        ranked.into_iter().map(|(i, _)| i).collect()
    };
    if let Some(exact) = matches.iter().position(|r| r["topic"] == topic_key(query)) {
        ordered.retain(|&i| i != exact);
        ordered.insert(0, exact);
    }
    let hits: Vec<_> = ordered.into_iter().take(8).map(|i| &matches[i]).collect();
    let old_text: Vec<_> = legacy
        .iter()
        .map(|r| r.payload["text"].as_str().unwrap_or(""))
        .collect();
    let summaries:Vec<_>=rank(query,&old_text).into_iter().take(4).map(|(i,_)|{
        let r=&legacy[i];json!({"status":"legacy_summary","id":r.payload["id"],"origin":r.origin,"timestamp":r.payload["timestamp"],"summary":r.payload["text"]})
    }).collect();
    Ok(json!({"decisions":hits,"summaries":summaries}))
}
