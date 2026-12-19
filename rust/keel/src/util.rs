//! Small shared helpers: clock, hashing, character-safe cutting, scrubbing.
//!
//! Every piece of evidence text that Keel stores or shows to the agent goes
//! through `scrub_text` first and is cut afterwards, never the other way round:
//! cutting first can leave a token prefix shorter than the scrubber's minimum
//! match length.
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::atomic::{AtomicI64, Ordering};

/// Seconds since the Unix epoch. Injected so budgets are testable.
pub trait Clock {
    fn now(&self) -> i64;
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    }
}

/// A clock a test can move.
pub struct ManualClock(AtomicI64);

impl ManualClock {
    pub fn new(start: i64) -> Self {
        Self(AtomicI64::new(start))
    }
    pub fn advance(&self, secs: i64) {
        self.0.fetch_add(secs, Ordering::SeqCst);
    }
    pub fn set(&self, secs: i64) {
        self.0.store(secs, Ordering::SeqCst);
    }
}

impl Clock for ManualClock {
    fn now(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// First 16 hex digits of the SHA-256 of the canonical absolute project root.
pub fn project_id(root: &Path) -> String {
    sha256_hex(root.to_string_lossy().as_bytes())[..16].to_string()
}

/// Cut to at most `max` characters (not bytes), marking a cut with an ellipsis
/// that counts toward the limit.
pub fn cut_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    if max == 0 {
        return String::new();
    }
    let mut out: String = text.chars().take(max - 1).collect();
    out.push('\u{2026}');
    out
}

/// Collapse every run of whitespace (newlines included) to one space, then cut.
/// For showing a multi-line text, such as an imported ticket, on one line.
pub fn one_line(text: &str, max: usize) -> String {
    let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
    cut_chars(&joined, max)
}

/// The last `n` lines of `text`.
pub fn tail_lines(text: &str, n: usize) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(n);
    lines[start..].join("\n")
}

/// Upper bound on what is handed to the scrubber. Larger inputs keep their
/// tail, starting at a line boundary.
const SCRUB_INPUT_CAP: usize = 512 * 1024;

pub const WITHHELD: &str = "[output withheld: scrubber unavailable]";

/// Scrub secrets with LORE's scrubber. On any scrubber error the text is
/// replaced by a placeholder: an unscrubbed copy is never returned.
pub fn scrub_text(text: &str) -> String {
    let mut input = text;
    if input.len() > SCRUB_INPUT_CAP {
        let mut start = input.len() - SCRUB_INPUT_CAP;
        while !input.is_char_boundary(start) {
            start += 1;
        }
        input = &input[start..];
        if let Some(nl) = input.find('\n') {
            input = &input[nl + 1..];
        }
    }
    match lore_core::scrub::scrub(input) {
        Ok(s) => s,
        Err(_) => WITHHELD.to_string(),
    }
}

/// Scrub, then cut to `max` characters.
pub fn scrub_cut(text: &str, max: usize) -> String {
    cut_chars(&scrub_text(text), max)
}

/// `YYYY-MM-DD HH:MM:SSZ` for a Unix timestamp (proleptic Gregorian, UTC).
pub fn fmt_ts(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// Format a number without a trailing `.0` for whole values.
pub fn fmt_num(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        let s = format!("{v:.4}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cut_is_character_safe() {
        let s = "äöü€€€€€";
        let c = cut_chars(s, 4);
        assert_eq!(c.chars().count(), 4);
        assert!(c.ends_with('\u{2026}'));
        assert_eq!(cut_chars("abc", 3), "abc");
    }

    #[test]
    fn timestamps_format() {
        assert_eq!(fmt_ts(0), "1970-01-01 00:00:00Z");
        assert_eq!(fmt_ts(1_766_102_400), "2025-12-19 00:00:00Z");
    }

    #[test]
    fn numbers_format() {
        assert_eq!(fmt_num(120.0), "120");
        assert_eq!(fmt_num(0.5), "0.5");
        assert_eq!(fmt_num(-3.25), "-3.25");
    }

    #[test]
    fn scrub_removes_a_token_and_keeps_text() {
        let s =
            scrub_text("build failed\nAuthorization: Bearer abcdefghijklmnopqrstuvwxyz123456\n");
        assert!(s.contains("build failed"));
        assert!(!s.contains("abcdefghijklmnopqrstuvwxyz123456"));
    }

    #[test]
    fn project_id_is_16_hex() {
        let id = project_id(Path::new("/a/b"));
        assert_eq!(id.len(), 16);
        assert!(id.bytes().all(|b| b.is_ascii_hexdigit()));
    }

    #[test]
    fn one_line_collapses_whitespace_before_cutting() {
        assert_eq!(one_line("# T\n\nbody  text\n", 50), "# T body text");
        assert_eq!(one_line("a b c d e f", 5), "a b \u{2026}");
    }
}
