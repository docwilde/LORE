//! Local diagnostic evidence, deliberately separate from the lossy review digest.
//! Provider flags describe observations; only a host-run verifier can check a task.
use crate::{config, files, Error, Result};
use serde_json::{json, Value};
use std::{fs::File, io::{BufRead, BufReader, Seek}, path::Path};

// Leave room for the standalone carrier's pretty JSON within its 1 MiB frame.
pub const ARTIFACT_CAP: usize = 512 * 1024;
const EVENT_CAP: usize = 32 * 1024;
const LINE_CAP: u64 = 8 * 1024 * 1024;

pub fn valid_hash(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Content-addressed local objects are never replaced by a different byte sequence.
pub(crate) fn put(cfg: &config::Config, area: &str, value: &Value) -> Result<String> {
    let bytes = serde_json::to_vec(value).map_err(|_| Error::InvalidRequest)?;
    if bytes.len() > ARTIFACT_CAP { return Err(Error::TooLarge); }
    let hash = crate::digest(&bytes);
    let path = cfg.root.join(area).join(format!("{hash}.json"));
    let _evidence = crate::retention::evidence_lock(cfg)?;
    crate::retention::verify_trace_references(cfg, value)?;
    let _lock = files::Locks::acquire(&cfg.root, std::slice::from_ref(&path), cfg.timeout)?;
    if path.try_exists()? {
        if files::read_regular(&path, ARTIFACT_CAP)? != bytes { return Err(Error::Changed); }
    } else {
        files::atomic_write(&path, &bytes)?;
    }
    Ok(hash)
}

/// Retention accepts only intact, recognized diagnostic objects. Evaluation
/// traces and other content-addressed evidence are never retention candidates.
pub(crate) fn validate_trace(bytes: &[u8], hash: &str) -> Result<Value> {
    if !valid_hash(hash) || crate::digest(bytes) != hash { return Err(Error::Changed); }
    let trace: Value = serde_json::from_slice(bytes).map_err(|_| Error::InvalidRequest)?;
    if trace["schema"] != "lore.diagnostic-trace.v1"
        || !trace["session_id"].as_str().is_some_and(config::valid_id)
        || !matches!(trace["engine"].as_str(), Some("claude" | "codex"))
        || !trace["source_sha256"].as_str().is_some_and(valid_hash)
        || trace["source_bytes"].as_u64().is_none()
        || trace["task_outcome"] != "unverified"
        || !trace["events"].is_array() || !trace["complete"].is_boolean()
        || trace.get("captured_at_unix_seconds").is_some_and(|v| v.as_u64().is_none())
        || ["source_lines", "truncated_events", "dropped_events", "unsupported_blocks"]
            .iter().any(|key| trace[key].as_u64().is_none()) {
        return Err(Error::InvalidRequest);
    }
    Ok(trace)
}

pub(crate) fn get(cfg: &config::Config, area: &str, hash: &str) -> Result<Value> {
    if !valid_hash(hash) { return Err(Error::InvalidRequest); }
    let bytes = files::read_regular(&cfg.root.join(area).join(format!("{hash}.json")), ARTIFACT_CAP)?;
    if crate::digest(&bytes) != hash { return Err(Error::Changed); }
    serde_json::from_slice(&bytes).map_err(|_| Error::InvalidRequest)
}

struct Trace {
    events: Vec<Value>, bytes: usize, clipped: usize, dropped: usize, unsupported: usize,
}
impl Trace {
    fn event(&mut self, line: usize, kind: &str, id: &Value, name: &Value,
             content: &Value, error: &Value) -> Result<()> {
        // Scrub the entire field before clipping: credentials spanning the boundary
        // must not leave a usable prefix. JSON preserves multiline observations.
        let text = content.as_str().map(str::to_owned).unwrap_or_else(|| content.to_string());
        let text = crate::scrub::scrub(&text)?;
        let clipped = text.len() > EVENT_CAP;
        let end = if clipped {
            let mut end = EVENT_CAP;
            while !text.is_char_boundary(end) { end -= 1; }
            end
        } else { text.len() };
        let event = json!({"sequence":self.events.len(),"source_line":line,"kind":kind,
            "call_id":crate::scrub::scrub(id.as_str().unwrap_or(""))?,
            "tool":crate::scrub::scrub(name.as_str().unwrap_or(""))?,
            "content":&text[..end],"content_sha256":crate::digest(text.as_bytes()),
            "content_bytes":text.len(),"truncated":clipped,
            "provider_is_error":error.as_bool(),"verification":"unverified"});
        let n = serde_json::to_vec(&event).map_err(|_| Error::InvalidRequest)?.len();
        if self.bytes + n > ARTIFACT_CAP - 8192 { self.dropped += 1; }
        else { self.bytes += n; self.clipped += usize::from(clipped); self.events.push(event); }
        Ok(())
    }
}

pub fn parse(file: &File, codex: bool) -> Result<Value> {
    parse_prefix(file, codex, u64::MAX)
}
fn parse_prefix(file: &File, codex: bool, size: u64) -> Result<Value> {
    use std::io::Read;
    let mut copy = file.try_clone()?;
    copy.rewind()?;
    let mut reader = BufReader::new(copy.take(size));
    let mut trace = Trace { events:vec![], bytes:0, clipped:0, dropped:0, unsupported:0 };
    let mut line = Vec::new();
    let mut lines = 0;
    loop {
        line.clear();
        let n = reader.by_ref().take(LINE_CAP + 1).read_until(b'\n', &mut line)?;
        if n == 0 { break; }
        if n as u64 > LINE_CAP { return Err(Error::TooLarge); }
        lines += 1;
        let v: Value = match serde_json::from_slice(&line) {
            Ok(v) => v,
            // The last line of a session that is still being written.
            Err(_) if size != u64::MAX && line.last() != Some(&b'\n') => {
                trace.dropped += 1;
                break;
            }
            Err(_) => return Err(Error::InvalidRequest),
        };
        if !v.is_object() { return Err(Error::InvalidRequest); }
        if codex {
            if v["type"] != "response_item" { continue; }
            let p = &v["payload"];
            match p["type"].as_str().unwrap_or("") {
                "message" => {
                    let role = p["role"].as_str().unwrap_or("");
                    if !matches!(role, "user" | "assistant") { continue; }
                    for b in p["content"].as_array().ok_or(Error::InvalidRequest)? {
                        if matches!(b["type"].as_str(), Some("input_text" | "output_text")) {
                            trace.event(lines, role, &Value::Null, &Value::Null, &b["text"], &Value::Null)?;
                        } else { trace.unsupported += 1; }
                    }
                }
                "function_call" | "custom_tool_call" | "local_shell_call" | "tool_search_call" | "web_search_call" => {
                    let content = p.get("arguments").or_else(||p.get("input")).or_else(||p.get("action")).unwrap_or(&Value::Null);
                    trace.event(lines, "action", p.get("call_id").unwrap_or(&p["id"]), p.get("name").unwrap_or(&p["type"]), content, &Value::Null)?;
                }
                "function_call_output" | "custom_tool_call_output" | "tool_search_output" => {
                    trace.event(lines, "observation", &p["call_id"], &Value::Null,
                        p.get("output").or_else(||p.get("tools")).unwrap_or(&Value::Null), &p["is_error"])?;
                }
                // Reasoning and encrypted/image payloads are not text evidence.
                _ => trace.unsupported += 1,
            }
        } else {
            let role = v["type"].as_str().unwrap_or("");
            if !matches!(role, "user" | "assistant") || v["isMeta"] == true { continue; }
            let content = &v["message"]["content"];
            if content.is_string() {
                trace.event(lines, role, &Value::Null, &Value::Null, content, &Value::Null)?;
            } else {
                for b in content.as_array().ok_or(Error::InvalidRequest)? {
                    match b["type"].as_str().unwrap_or("") {
                        "text" => trace.event(lines, role, &Value::Null, &Value::Null, &b["text"], &Value::Null)?,
                        "tool_use" => trace.event(lines, "action", &b["id"], &b["name"], &b["input"], &Value::Null)?,
                        "tool_result" => trace.event(lines, "observation", &b["tool_use_id"], &Value::Null, &b["content"], &b["is_error"])?,
                        _ => trace.unsupported += 1,
                    }
                }
            }
        }
    }
    Ok(json!({"events":trace.events,"source_lines":lines,"truncated_events":trace.clipped,
        "dropped_events":trace.dropped,"unsupported_blocks":trace.unsupported,
        "complete":trace.clipped == 0 && trace.dropped == 0 && trace.unsupported == 0}))
}

pub fn capture(cfg: &config::Config, req: &Value) -> Result<Value> {
    let path = Path::new(req["transcript"].as_str().ok_or(Error::InvalidRequest)?);
    let sid = req["session_id"].as_str().filter(|s|config::valid_id(s)).ok_or(Error::InvalidRequest)?;
    let engine = req["engine"].as_str().filter(|s|matches!(*s,"claude"|"codex")).ok_or(Error::InvalidRequest)?;
    let (file, proof) = crate::review::snapshot_source(path)?;
    let trace = parse(&file, engine == "codex")?;
    let (_, after) = crate::review::snapshot_source(path)?;
    if proof != after { return Err(Error::Changed); }
    save(cfg, trace, sid, engine, (&proof["sha256"], &proof["size"]))
}
/// Capture what a review reads: the first `size` bytes of a session, which can
/// grow meanwhile. The review has checked their `hash`, and does so again.
pub(crate) fn capture_reviewed(cfg: &config::Config, (file, hash, size): (&File, &str, u64),
        sid: &str, engine: &str) -> Result<Value> {
    let trace = parse_prefix(file, engine == "codex", size)?;
    save(cfg, trace, sid, engine, (&json!(hash), &json!(size)))
}
fn save(cfg: &config::Config, mut trace: Value, sid: &str, engine: &str,
        (hash_of_source, size): (&Value, &Value)) -> Result<Value> {
    trace["schema"] = json!("lore.diagnostic-trace.v1");
    trace["session_id"] = json!(sid);
    trace["engine"] = json!(engine);
    trace["source_sha256"] = hash_of_source.clone();
    trace["source_bytes"] = size.clone();
    trace["task_outcome"] = json!("unverified");
    // Recapturing the same old transcript must create fresh bytes: a count
    // limit cannot evict an in-flight review by reusing an aged object.
    trace["captured_at_unix_seconds"] = json!(std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH).map_err(|_| Error::Unavailable)?.as_secs());
    let hash = put(cfg, "diagnostic-traces", &trace)?;
    let retention = crate::retention::automatic(cfg).unwrap_or_else(|e|
        json!({"status":"refused","error_code":e.code()}));
    Ok(json!({"sha256":hash,"source_sha256":hash_of_source,"events":trace["events"].as_array().map(Vec::len),
        "complete":trace["complete"],"task_outcome":"unverified","retention":retention}))
}

pub fn show(cfg: &config::Config, req: &Value) -> Result<Value> {
    get(cfg, "diagnostic-traces", req["sha256"].as_str().ok_or(Error::InvalidRequest)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    fn parsed(rows: &[Value], codex: bool) -> Value {
        let mut f = tempfile::tempfile().unwrap();
        for row in rows { writeln!(f,"{row}").unwrap(); }
        parse(&f,codex).unwrap()
    }
    #[test]
    fn successful_observations_are_linked_and_never_task_verification() {
        for codex in [false,true] {
            let rows = if codex { vec![
                json!({"type":"response_item","payload":{"type":"function_call","name":"exec_command","call_id":"a","arguments":"{\"cmd\":\"cargo test\"}"}}),
                json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"a","output":"all tests passed\n42 cases"}})
            ] } else { vec![
                json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"a","name":"Bash","input":{"command":"cargo test"}}]}}),
                json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"a","content":"all tests passed\n42 cases","is_error":false}]}})
            ] };
            let trace = parsed(&rows,codex);
            assert_eq!(trace["events"][1]["call_id"],"a");
            assert_eq!(trace["events"][1]["kind"],"observation");
            assert_eq!(trace["events"][1]["content"],"all tests passed\n42 cases");
            assert_eq!(trace["events"][1]["verification"],"unverified");
            assert_eq!(trace["complete"],true);
        }
    }
    #[test]
    fn clipping_and_unsupported_content_are_explicit() {
        let t = parsed(&[json!({"type":"assistant","message":{"content":[
            {"type":"text","text":"trace output ".repeat(EVENT_CAP/10)}, {"type":"image"}]}})],false);
        assert_eq!(t["complete"],false);
        assert_eq!(t["truncated_events"],1);
        assert_eq!(t["unsupported_blocks"],1);
    }
    #[test]
    fn source_is_scrubbed_before_any_cut_and_tampered_objects_refuse() {
        let secret=format!("sk-{}","a".repeat(80));
        let text=format!("{}{}", "ordinary output ".repeat(EVENT_CAP/16),secret);
        let t=parsed(&[json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"a","content":text,"is_error":true}]}})],false);
        assert!(!t.to_string().contains("sk-"));
        assert_eq!(t["events"][0]["provider_is_error"],true);
        let dir=tempfile::tempdir().unwrap(); let cfg=config::Config::for_root(dir.path().join("store"));
        let hash=put(&cfg,"diagnostic-traces",&t).unwrap();
        files::atomic_write(&cfg.root.join("diagnostic-traces").join(format!("{hash}.json")),b"{}").unwrap();
        assert_eq!(get(&cfg,"diagnostic-traces",&hash),Err(Error::Changed));
    }

    #[test]
    fn capture_persists_a_recent_timestamp_and_a_valid_retention_candidate() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = config::Config::for_root(dir.path().join("store"));
        let transcript = dir.path().join("session.jsonl");
        std::fs::write(&transcript,b"{\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"user\",\"content\":[{\"type\":\"input_text\",\"text\":\"hello\"}]}}\n").unwrap();
        let result = capture(&cfg,&json!({"transcript":transcript,"session_id":"test","engine":"codex"})).unwrap();
        let hash = result["sha256"].as_str().unwrap();
        let bytes = files::read_regular(&cfg.root.join("diagnostic-traces").join(format!("{hash}.json")),ARTIFACT_CAP).unwrap();
        let trace = validate_trace(&bytes,hash).unwrap();
        let at = trace["captured_at_unix_seconds"].as_u64().unwrap();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        assert!(now >= at && now-at < 60);
        assert!(result["retention"].is_object());
    }
}
