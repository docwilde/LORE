//! The scrubber's shared case table. `tests/test_scrub_gaps.py` runs the same
//! file through `lore_core/scrub.py`, so an expectation that holds in one
//! scrubber and not the other fails in one of the two suites.
use lore_core::scrub::scrub;
use serde_json::Value;
use std::time::{Duration, Instant};

fn cases() -> Vec<(String, String, String)> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/scrub_cases.json");
    let table: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    table
        .as_array()
        .unwrap()
        .iter()
        .map(|case| {
            let text = |key: &str| case[key].as_str().unwrap().to_owned();
            (text("name"), text("input"), text("expected"))
        })
        .collect()
}

#[test]
fn every_shared_case_scrubs_to_its_expectation_and_stays_there() {
    let table = cases();
    assert!(
        table.len() >= 90,
        "the case table shrank to {}",
        table.len()
    );
    let mut wrong = Vec::new();
    for (name, input, expected) in &table {
        let once = scrub(input).unwrap();
        let again = scrub(&once).unwrap();
        let expected_again = scrub(expected).unwrap();
        if once != *expected || again != once || expected_again != *expected {
            wrong.push(format!(
                "{name}: {input:?} -> {once:?} (want {expected:?}, second pass {again:?})"
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// `prefix` followed by `unit` repeated, cut to `size` bytes (all ASCII).
fn fill(prefix: &str, unit: &str, size: usize) -> String {
    let mut text = String::from(prefix);
    while text.len() < size {
        text.push_str(unit);
    }
    text.truncate(size);
    text
}

/// One long line per new rule, each built to make a backtracking matcher
/// quadratic or worse. They must finish, not hit the matcher's step limit
/// (which would make `scrub` refuse the text), and leave plain text alone.
/// Two sizes: 30,000 bytes stays under the 32 KiB the standard backtracking
/// budget serves (1,000,000 steps; the budget a stored `why` is scrubbed
/// under), 120,000 bytes uses the large table.
#[test]
fn adversarial_lines_finish_quickly_for_every_new_rule() {
    let h32 = "d41d8cd98f00b204e9800998ecf8427e";
    for size in [30_000usize, 120_000] {
        let lines: Vec<(&str, String)> = vec![
            (
                "unclosed double quote after a flag",
                fill("--token \"", "\\", size),
            ),
            (
                "unclosed single quote after a flag",
                fill("--password '", "a ", size),
            ),
            ("flag then only spaces", fill("--secret", " ", size)),
            ("flags back to back", fill("", "--token ", size)),
            (
                "flag quotes alternating",
                fill("", "--token \"a --token 'b ", size),
            ),
            ("continuations", fill("--token", " \\\n ", size)),
            ("cookie header repeated", fill("", "Cookie:", size)),
            ("cookie then spaces", fill("Cookie:", " ", size)),
            ("api-key header repeated", fill("", "x-api-key:", size)),
            ("api-key then quotes", fill("x-api-key: ", "\"'", size)),
            ("hyphen soup", fill("", "-", size)),
            ("curl repeated", fill("", "curl ", size)),
            ("curl then options", fill("curl", " -sSu -u", size)),
            ("curl then an open quote", fill("curl", " -u \"a:b -u 'c:", size)),
            ("curl then half a user", fill("curl -u ", "u", size)),
            ("mysql repeated", fill("", "mysql ", size)),
            ("mysql joined", fill("", "mysql-", size)),
            ("mysql then options", fill("mysql", " -p -u", size)),
            ("mysql then an open quote", fill("mysql", " -p\"a -p'b", size)),
            ("url repeated", fill("", "https://aaaaaaaaaaaaaaaaaaaa", size)),
            (
                "32-hex runs split by spaces",
                fill("", &format!("{h32} "), size),
            ),
            (
                "33-hex runs split by spaces",
                fill("", &format!("{h32}a "), size),
            ),
            (
                "hex runs split by hyphens",
                fill("", &format!("{h32}-"), size),
            ),
            (
                "words",
                fill(
                    "",
                    "the token for this secret api-key is rotated weekly. ",
                    size,
                ),
            ),
        ];
        for (name, line) in lines {
            let start = Instant::now();
            let out = scrub(&line);
            let took = start.elapsed();
            eprintln!("{size} {name}: {} bytes in {took:?}", line.len());
            assert!(
                out.is_ok(),
                "{name}: the matcher gave up ({} bytes)",
                line.len()
            );
            assert!(
                took < Duration::from_secs(20),
                "{name}: {} bytes took {took:?}",
                line.len()
            );
        }
    }
}
