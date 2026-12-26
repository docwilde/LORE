//! Native ingestion choke point. A matcher failure refuses data, never leaks it.
use crate::{Error, Result, MAX_FRAME_BYTES};
use fancy_regex::{Captures, Regex, RegexBuilder};
use serde::Deserialize;
use std::sync::OnceLock;

#[derive(Deserialize)]
struct Pattern {
    kind: String,
    pattern: String,
    flags: u32,
}
/// Texts up to this size use the standard backtracking budget. Larger inputs
/// use the large table: the budget is cumulative over one search and the key
/// value patterns spend roughly ten steps per byte, so one budget cannot serve
/// a 100 KB message. Matching results are identical; only the bound differs.
const LARGE_INPUT_BYTES: usize = 32 * 1024;
const BACKTRACK_LIMIT: usize = 1_000_000;
const BACKTRACK_LIMIT_LARGE: usize = 128 * MAX_FRAME_BYTES;
type Table = Vec<(String, Regex)>;
static PATTERNS: OnceLock<Result<Table>> = OnceLock::new();
static PATTERNS_LARGE: OnceLock<Result<Table>> = OnceLock::new();
fn build(limit: usize) -> Result<Table> {
    let source: Vec<Pattern> =
        serde_json::from_str(include_str!("scrub_patterns.json")).map_err(|_| Error::Unavailable)?;
    source
        .into_iter()
        .map(|p| {
            let flags = match (p.flags & 2 != 0, p.flags & 16 != 0) {
                (true, true) => "(?is)",
                (true, false) => "(?i)",
                (false, true) => "(?s)",
                _ => "",
            };
            let regex = RegexBuilder::new(&format!("{flags}{}", p.pattern.replace("\\Z", "\\z")))
                .backtrack_limit(limit)
                .build()
                .map_err(|_| Error::Unavailable)?;
            Ok((p.kind, regex))
        })
        .collect()
}
fn patterns() -> Result<&'static Table> {
    PATTERNS
        .get_or_init(|| build(BACKTRACK_LIMIT))
        .as_ref()
        .map_err(|e| *e)
}
fn patterns_for(len: usize) -> Result<&'static Table> {
    if len <= LARGE_INPUT_BYTES {
        return patterns();
    }
    PATTERNS_LARGE
        .get_or_init(|| build(BACKTRACK_LIMIT_LARGE))
        .as_ref()
        .map_err(|e| *e)
}
fn pointer(value: &str) -> bool {
    let lower = value.to_lowercase();
    let reference = value
        .strip_prefix("op://")
        .or_else(|| lower.strip_prefix("vault://"))
        .or_else(|| lower.strip_prefix("vault:"))
        .or_else(|| lower.strip_prefix("keyring://"));
    if let Some(tail) = reference {
        return !tail.is_empty()
            && !tail
                .chars()
                .any(|c| c.is_whitespace() || matches!(c, ',' | '='));
    }
    let variable = value
        .strip_prefix("${")
        .and_then(|s| s.strip_suffix('}'))
        .or_else(|| value.strip_prefix('$'));
    if let Some(variable) = variable {
        return variable
            .as_bytes()
            .first()
            .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_')
            && variable
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_');
    }
    value
        .strip_prefix('<')
        .and_then(|s| s.strip_suffix('>'))
        .is_some_and(|s| {
            !s.is_empty()
                && !s
                    .chars()
                    .any(|c| c.is_whitespace() || matches!(c, '<' | '>'))
        })
}
fn group<'a>(caps: &Captures<'a, str>, index: usize) -> Result<&'a str> {
    caps.get(index)
        .map(|m| m.as_str())
        .ok_or(Error::Unavailable)
}
fn replacement(kind: &str, caps: &Captures<'_, str>, text: &str) -> Result<String> {
    let matched = caps.get(0).ok_or(Error::Unavailable)?;
    let value = matched.as_str();
    match kind {
        // Secret flags carry no eight-character floor (see scrub_patterns.json
        // and lore_core/scrub.py): an empty value and a pointer are kept.
        "FLAG_SECRET_QUOTED" | "MYSQL_PASS_QUOTED" => {
            let key = group(caps, 1)?;
            let sep = group(caps, 2)?;
            let quote = group(caps, 3)?;
            let value = group(caps, 4)?;
            Ok(if value.trim().is_empty() || pointer(value) {
                matched.as_str().into()
            } else {
                format!("{key}{sep}{quote}[REDACTED:value]{quote}")
            })
        }
        "COOKIE_HEADER" => {
            let name = group(caps, 1)?;
            let sep = group(caps, 2)?;
            Ok(format!("{name}{sep}[REDACTED:cookie]"))
        }
        "KV_SECRET_QUOTED" => {
            let key = group(caps, 1)?;
            let sep = group(caps, 2)?;
            let quote = group(caps, 3)?;
            let value = group(caps, 4)?;
            Ok(if value.trim().chars().count() < 8 || pointer(value) {
                matched.as_str().into()
            } else {
                format!("{key}{sep}{quote}[REDACTED:value]{quote}")
            })
        }
        "CURL_USER_QUOTED" => {
            let (key, sep) = (group(caps, 1)?, group(caps, 2)?);
            let (quote, user) = (group(caps, 3)?, group(caps, 4)?);
            let value = group(caps, 5)?;
            Ok(if value.trim().is_empty() || pointer(value) {
                matched.as_str().into()
            } else {
                format!("{key}{sep}{quote}{user}[REDACTED:value]{quote}")
            })
        }
        "KV_SECRET" | "FLAG_SECRET" | "HEADER_SECRET" | "CURL_USER" | "MYSQL_PASS" => {
            let key = group(caps, 1)?;
            let sep = group(caps, 2)?;
            let value = group(caps, 3)?;
            if pointer(value) {
                return Ok(matched.as_str().into());
            }
            // Signed historical notes may already contain a scrub marker
            // followed by punctuation. Replaying them must not append another
            // closing bracket on every receiver pass.
            if value
                .strip_prefix("[REDACTED:")
                .and_then(|rest| rest.split_once(']'))
                .is_some_and(|(marker_kind, tail)| {
                    let generated = matches!(marker_kind, "value" | "hex" | "base64" | "cookie")
                        || patterns().is_ok_and(|known| {
                            known.iter().any(|(name, _)| name == marker_kind)
                        });
                    generated && tail.chars().all(|c| "\"'`,;)]}>".contains(c))
                })
            {
                return Ok(matched.as_str().into());
            }
            let body = value.trim_end_matches(|c| "\"'`,;)]}>".contains(c));
            Ok(if body.is_empty() || pointer(body) {
                matched.as_str().into()
            } else {
                format!("{key}{sep}[REDACTED:value]{}", &value[body.len()..])
            })
        }
        "HEX_RUN" | "HEX_KEY" => Ok("[REDACTED:hex]".into()),
        "BASE64_RUN" => {
            let fingerprint = value.len() == 43
                && !value.contains('=')
                && matched.start() >= 7
                && text.get(matched.start() - 7..matched.start()) == Some("SHA256:");
            Ok(if fingerprint || path_like(value) {
                value.into()
            } else {
                "[REDACTED:base64]".into()
            })
        }
        kind => Ok(format!("[REDACTED:{kind}]")),
    }
}
/// A path, not a key whose alphabet has the separator: all its parts are short,
/// or all of them read like names.
fn path_like(run: &str) -> bool {
    let mut parts = run.split('/');
    !run.contains(['+', '='])
        && run.contains('/')
        && (parts.clone().all(|part| part.len() < SHORT_PART) || parts.all(name_like))
}
const SHORT_PART: usize = 16;
/// Words, joined in camel case and with a number at the end at most. Random
/// characters mix digits in, change case more often and go longer without a vowel.
fn name_like(part: &str) -> bool {
    if part.len() < SHORT_PART && !part.contains(|c: char| c.is_ascii_uppercase()) {
        return true;
    }
    let name = part.trim_end_matches(|c: char| c.is_ascii_digit());
    let (mut capitals, mut consonants) = (0, 0);
    for c in name.bytes() {
        if c.is_ascii_uppercase() {
            capitals += 1;
            consonants = 0;
        }
        consonants = if b"aeiouyAEIOUY".contains(&c) { 0 } else { consonants + 1 };
        if !c.is_ascii_alphabetic() || consonants > 5 {
            return false;
        }
    }
    let acronym = name.len() <= 4 && capitals == name.len();
    part.len() - name.len() <= 4 && (capitals <= 1 + name.len() / 5 || acronym)
}
/// Words without which a pattern cannot match. Looking for them is much faster
/// than trying a pattern that begins with a lookbehind at every position.
fn needles(kind: &str) -> &'static [&'static str] {
    match kind {
        "CURL_USER_QUOTED" | "CURL_USER" => &["curl"],
        "MYSQL_PASS_QUOTED" | "MYSQL_PASS" => &["mysql", "mariadb"],
        "url-token" => &["http"],
        _ => &[],
    }
}
pub fn scrub(text: &str) -> Result<String> {
    if text.len() > MAX_FRAME_BYTES {
        return Err(Error::TooLarge);
    }
    let mut text = text.to_owned();
    for (kind, regex) in patterns_for(text.len())? {
        let needles = needles(kind);
        if !needles.is_empty() && !needles.iter().any(|word| text.contains(word)) {
            continue;
        }
        let mut out = String::new();
        let mut offset = 0;
        for captures in regex.captures_iter(text.as_str()) {
            let captures = captures.map_err(|_| Error::Unavailable)?;
            let matched = captures.get(0).ok_or(Error::Unavailable)?;
            out.push_str(&text[offset..matched.start()]);
            out.push_str(&replacement(kind, &captures, &text)?);
            offset = matched.end();
            if out.len() > MAX_FRAME_BYTES {
                return Err(Error::TooLarge);
            }
        }
        out.push_str(&text[offset..]);
        if out.len() > MAX_FRAME_BYTES {
            return Err(Error::TooLarge);
        }
        text = out;
    }
    Ok(text)
}
/// A key that no pattern can match, which nearly all are: each credential with
/// a shape of its own is longer than this or has other characters.
fn field_name(key: &str) -> bool {
    key.len() < 20
        && key
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
}
pub fn scrub_json(value: &serde_json::Value) -> Result<serde_json::Value> {
    scrub_json_with_digests(value, &[])
}

/// Preserve named digests in JSON serialized from typed local output.
pub(crate) fn scrub_json_with_digests(
    value: &serde_json::Value,
    digest_fields: &[&str],
) -> Result<serde_json::Value> {
    use serde_json::Value;
    fn walk(value: &Value, depth: usize, digest_fields: &[&str]) -> Result<Value> {
        if depth > 32 {
            return Err(Error::TooLarge);
        }
        Ok(match value {
            Value::String(s) => Value::String(scrub(s)?),
            Value::Array(a) => Value::Array(
                a.iter()
                    .map(|v| walk(v, depth + 1, digest_fields))
                    .collect::<Result<_>>()?,
            ),
            Value::Object(o) => {
                let mut out = serde_json::Map::new();
                for (k, v) in o {
                    let clean = if digest_fields.contains(&k.as_str())
                        && v.as_str().is_some_and(|s| {
                            s.len() == 64 && s.bytes().all(|byte| byte.is_ascii_hexdigit())
                        })
                    {
                        v.clone()
                    } else {
                        walk(v, depth + 1, digest_fields)?
                    };
                    let k = if field_name(k) { k.clone() } else { scrub(k)? };
                    // Two keys that scrub to one would drop a value.
                    if out.insert(k, clean).is_some() {
                        return Err(Error::InvalidRequest);
                    }
                }
                Value::Object(out)
            }
            _ => value.clone(),
        })
    }
    if serde_json::to_vec(value)
        .map_err(|_| Error::InvalidRequest)?
        .len()
        > MAX_FRAME_BYTES
    {
        return Err(Error::TooLarge);
    }
    walk(value, 0, digest_fields)
}
#[cfg(test)]
mod tests {
    use super::*;
    /// A key can have short parts only by chance, and is kept then as before. What
    /// spares a path with long names must not let another one through.
    #[test]
    fn random_keys_do_not_read_like_names() {
        let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut state = 0x2545_f491_4f6c_dd1du64;
        for length in [40, 43, 64, 86] {
            for _ in 0..300_000 {
                let key = (0..length)
                    .map(|_| {
                        state ^= state << 13;
                        state ^= state >> 7;
                        state ^= state << 17;
                        alphabet[(state >> 32) as usize % 64] as char
                    })
                    .collect::<String>();
                let short = key.split('/').all(|part| part.len() < SHORT_PART);
                assert!(short || !path_like(&key), "{key}");
            }
        }
    }
    #[test]
    fn keys_of_objects_are_scrubbed_like_their_values() {
        use serde_json::json;
        let secret = "curl --token abc123def";
        let clean = "curl --token [REDACTED:value]";
        let nested = json!({"a":[{secret:{"b":1}}],"sha256":"a".repeat(64)});
        assert_eq!(
            scrub_json_with_digests(&nested, &["sha256"]).unwrap(),
            json!({"a":[{clean:{"b":1}}],"sha256":"a".repeat(64)})
        );
        assert_eq!(scrub_json(&json!({clean:2})).unwrap(), json!({clean:2}));
        // Keeping one of two values would lose the other.
        let clash = json!({secret:1,"curl --token xyz987654":2});
        assert_eq!(scrub_json(&clash), Err(Error::InvalidRequest));
    }
    #[test]
    fn redacts_credentials_but_preserves_references_and_public_fingerprint() {
        let text="password='long secret phrase' token=${MY_TOKEN} token=op://vault/item/field ghp_abcdefghijklmnopqrstuvwxyz0123456789";
        let clean = scrub(text).unwrap();
        assert!(clean.contains("password='[REDACTED:value]'"));
        assert!(clean.contains("token=${MY_TOKEN}"));
        assert!(clean.contains("token=op://vault/item/field"));
        assert!(!clean.contains("ghp_"));
        let fingerprint = format!("SHA256:{}", "g".repeat(42) + "+");
        assert_eq!(scrub(&fingerprint).unwrap(), fingerprint);
    }

    #[test]
    fn texts_far_past_the_standard_backtracking_budget_are_still_scrubbed() {
        // The key-value patterns spend ~10 backtracking steps per byte, so a
        // ~110 KB message used to exhaust the 1M budget and refuse the whole
        // transcript.
        let filler = "the token for this secret _key is rotated weekly. ".repeat(3000);
        assert!(filler.len() > 100_000);
        let secret = "sk-abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ012345";
        let text = format!("{filler} password='long secret phrase' {secret} {filler}");
        let clean = scrub(&text).unwrap();
        assert!(clean.contains("password='[REDACTED:value]'"));
        assert!(!clean.contains("sk-"));
        assert!(clean.len() < text.len());
        let huge = filler.repeat(6);
        assert!(huge.len() > 800_000 && huge.len() < crate::MAX_FRAME_BYTES);
        assert_eq!(scrub(&huge).unwrap(), huge);
    }

    #[test]
    fn replay_of_an_existing_redaction_does_not_grow_brackets() {
        let already = "token=[REDACTED:value]] and password=[REDACTED:value]";
        assert_eq!(scrub(already).unwrap(), already);
        let first = scrub("token=unmistakably-secret]").unwrap();
        assert_eq!(scrub(&first).unwrap(), first);
        assert_eq!(
            scrub("token=[REDACTED:NeverShareThisSecret]").unwrap(),
            "token=[REDACTED:value]]"
        );
    }
}
