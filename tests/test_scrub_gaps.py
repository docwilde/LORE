# SPDX-License-Identifier: AGPL-3.0-only
"""The four scrubber gaps found against InkWatch (space-separated secret
flags, API-key headers, Cookie headers, 32-character hex keys), and the parity
of the Python scrubber with the Rust one.

Three things are checked here:

* tests/fixtures/scrub_cases.json, a table of input and expected output that
  rust/lore-core/tests/scrub_cases.rs runs through the Rust scrubber too.
* The pattern table: rust/lore-core/src/scrub_patterns.json must hold the same
  patterns, flags and order as lore_core/scrub.py runs.
* Long adversarial lines finish quickly, so none of the new patterns can be
  made to backtrack badly.

Run: python3 tests/test_scrub_gaps.py
"""

import json
import os
import sys
import tempfile
import time
import unittest
from pathlib import Path

# Same convention as the other test files: nothing may reach the real store.
os.environ["LORE_ROOT"] = tempfile.mkdtemp(prefix="lore-test-")

REPO = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(REPO))

from lore_core import scrub as S  # noqa: E402

CASES = json.loads((REPO / "tests" / "fixtures" / "scrub_cases.json").read_text())
PATTERNS = json.loads(
    (REPO / "rust" / "lore-core" / "src" / "scrub_patterns.json").read_text())


class TestSharedCases(unittest.TestCase):
    def test_table_is_not_empty(self):
        self.assertGreaterEqual(len(CASES), 90)
        names = [c["name"] for c in CASES]
        self.assertEqual(len(names), len(set(names)), "case names must be unique")

    def test_every_case_scrubs_to_its_expectation_and_stays_there(self):
        for case in CASES:
            with self.subTest(case["name"]):
                once = S.scrub_secrets(case["input"])
                self.assertEqual(once, case["expected"])
                # Scrubbing the output again changes nothing, and neither
                # does scrubbing the expectation.
                self.assertEqual(S.scrub_secrets(once), once)
                self.assertEqual(S.scrub_secrets(case["expected"]), case["expected"])


class TestPatternTableParity(unittest.TestCase):
    """rust/lore-core/src/scrub_patterns.json is the Rust scrubber's whole
    pattern list. There is no other check that it and lore_core/scrub.py name
    the same patterns, so this is it."""

    @staticmethod
    def python_table():
        return [*S.SECRET_PATTERNS,
                ("COOKIE_HEADER", S.COOKIE_HEADER),
                ("HEADER_SECRET", S.HEADER_SECRET),
                ("FLAG_SECRET_QUOTED", S.FLAG_SECRET_QUOTED),
                ("FLAG_SECRET", S.FLAG_SECRET),
                ("CURL_USER_QUOTED", S.CURL_USER_QUOTED),
                ("CURL_USER", S.CURL_USER),
                ("MYSQL_PASS_QUOTED", S.MYSQL_PASS_QUOTED),
                ("MYSQL_PASS", S.MYSQL_PASS),
                ("KV_SECRET_QUOTED", S.KV_SECRET_QUOTED),
                ("KV_SECRET", S.KV_SECRET),
                ("HEX_RUN", S.HEX_RUN),
                ("HEX_KEY", S.HEX_KEY),
                ("BASE64_RUN", S.BASE64_RUN)]

    def test_same_kinds_in_the_same_order(self):
        self.assertEqual([k for k, _ in self.python_table()],
                         [p["kind"] for p in PATTERNS])

    def test_same_pattern_source_and_flags(self):
        for (kind, pat), entry in zip(self.python_table(), PATTERNS):
            with self.subTest(kind):
                self.assertEqual(pat.pattern, entry["pattern"])
                self.assertEqual(pat.flags, entry["flags"])

    def test_every_marker_kind_the_replay_guard_trusts_is_a_rust_kind(self):
        rust_kinds = {p["kind"] for p in PATTERNS}
        generated = {"value", "hex", "base64", "cookie"}
        self.assertEqual(S._MARKER_KINDS - generated - rust_kinds, set())
        self.assertEqual(rust_kinds - S._MARKER_KINDS, set())


def fill(prefix, unit, size):
    """`prefix` followed by `unit` repeated, cut to `size` characters."""
    return (prefix + unit * (size // len(unit) + 1))[:size]


class TestNewRulesAreLinear(unittest.TestCase):
    H32 = "d41d8cd98f00b204e9800998ecf8427e"

    def lines(self, size):
        h32 = self.H32
        return {
            "unclosed double quote after a flag": fill('--token "', "\\", size),
            "unclosed single quote after a flag": fill("--password '", "a ", size),
            "flag then only spaces": fill("--secret", " ", size),
            "flags back to back": fill("", "--token ", size),
            "flag quotes alternating": fill("", "--token \"a --token 'b ", size),
            "continuations": fill("--token", " \\\n ", size),
            "cookie header repeated": fill("", "Cookie:", size),
            "cookie then spaces": fill("Cookie:", " ", size),
            "api-key header repeated": fill("", "x-api-key:", size),
            "api-key then quotes": fill("x-api-key: ", "\"'", size),
            "hyphen soup": fill("", "-", size),
            "curl repeated": fill("", "curl ", size),
            "curl then options": fill("curl", " -sSu -u", size),
            "curl then an open quote": fill("curl", " -u \"a:b -u 'c:", size),
            "curl then half a user": fill("curl -u ", "1", size),
            "mysql repeated": fill("", "mysql ", size),
            "mysql then options": fill("mysql", " -p -u", size),
            "mysql then an open quote": fill("mysql", " -p\"a -p'b", size),
            "32-hex runs split by spaces": fill("", h32 + " ", size),
            "33-hex runs split by spaces": fill("", h32 + "a ", size),
            "words": fill("", "the token for this secret api-key is rotated weekly. ", size),
        }

    def test_each_line_finishes_quickly(self):
        # 30,000 stays under the 32 KiB the Rust scrubber's standard
        # backtracking budget serves; 120,000 uses its large table. (A bare
        # run of letters is left out: the existing `conn-string` rule is
        # quadratic on one in Python, 60,000 characters take about 11 s, and
        # this file does not set out to measure it. For the same reason there
        # is no line of hex runs or of `mysql` joined by hyphens and none of
        # repeated URLs, which the Rust test has.)
        for size in (30_000, 120_000):
            for name, line in self.lines(size).items():
                with self.subTest(f"{size} {name}"):
                    start = time.monotonic()
                    S.scrub_secrets(line)
                    self.assertLess(time.monotonic() - start, 10.0)


class TestReplayGuard(unittest.TestCase):
    """The Rust scrubber stops a replayed `[REDACTED:...]` from growing a
    bracket on each pass. The Python one did not, so a note scrubbed twice
    became `token=[REDACTED:value]]`. The new flag and header rules go
    through the same code, which is why the guard was ported."""

    def test_replay_does_not_grow_brackets(self):
        already = "token=[REDACTED:value]] and password=[REDACTED:value]"
        self.assertEqual(S.scrub_secrets(already), already)
        first = S.scrub_secrets("token=unmistakably-secret]")
        self.assertEqual(first, "token=[REDACTED:value]]")
        self.assertEqual(S.scrub_secrets(first), first)

    def test_an_unknown_marker_is_still_redacted(self):
        self.assertEqual(S.scrub_secrets("token=[REDACTED:NeverShareThisSecret]"),
                         "token=[REDACTED:value]]")


if __name__ == "__main__":
    unittest.main()
