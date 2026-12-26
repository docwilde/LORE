# SPDX-License-Identifier: AGPL-3.0-only
"""`lore ask` gives a line repeated across sessions one slot (0.62.45).

The Python carrier mirrors the native one (rust/lore-core/src/standalone_ops.rs,
`ask`): session hits are read from a pool of 200 rows, a snippet that repeats an
earlier one is skipped, and up to 24 are kept. Before, the 12 best rows were
kept as they came, so a line said in many sessions (a status question, a
greeting) could fill every slot and push out the one message that answered.

Isolated LORE_ROOT/LORE_SKILLS_DIR/LORE_PROJECTS_DIR in a fresh temp dir, never
the real ~/.claude/lore. The index stage is switched off for the call so the
rows written here are the whole index.

Run: python3 tests/test_ask_distinct_hits.py
"""

import contextlib
import importlib.util
import io
import os
import tempfile
import unittest
from argparse import Namespace
from pathlib import Path
from unittest import mock

REPO_ROOT = Path(__file__).resolve().parent.parent
TMP = tempfile.mkdtemp(prefix="lore-test-ask-distinct-")
os.environ["LORE_ROOT"] = os.path.join(TMP, "root")
os.environ["LORE_SKILLS_DIR"] = os.path.join(TMP, "skills")
os.environ["LORE_PROJECTS_DIR"] = os.path.join(TMP, "projects")

_spec = importlib.util.spec_from_file_location("lore", REPO_ROOT / "bin" / "lore.py")
assert _spec is not None and _spec.loader is not None
lore = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(lore)

FILLER = "what did the deploy queue change today?"
ANSWER = "the deploy queue moved to the nightly window on the build host"


class TestAskGivesARepeatedLineOneSlot(unittest.TestCase):

    def test_an_answer_ranked_below_a_repeated_line_still_reaches_the_pack(self):
        conn = lore.db_connect()
        # 13 sessions say the same short line; it ranks above the longer answer
        # for the question, so 12 rows taken as they come are all filler.
        for i in range(13):
            conn.execute("INSERT INTO msg(session_id, project, ts, role, content) VALUES(?,?,?,?,?)",
                         (f"filler-{i}", "p", f"2026-01-{i + 1:02d}T00:00:00Z", "user", FILLER))
        conn.execute("INSERT INTO msg(session_id, project, ts, role, content) VALUES(?,?,?,?,?)",
                     ("answer", "p", "2026-02-01T00:00:00Z", "user", ANSWER))
        conn.commit()
        out = io.StringIO()
        with mock.patch.dict(os.environ, {"LORE_DISABLE_INDEX": "1"}), \
                contextlib.redirect_stdout(out), contextlib.redirect_stderr(io.StringIO()):
            lore.cmd_ask(Namespace(question="what did the deploy queue change", cwd=TMP))
        # Snippets mark matched terms with [ ]; compare the bare text.
        hits = out.getvalue().split("## Session hits", 1)[1].replace("[", "").replace("]", "")
        self.assertIn("nightly window", hits)
        self.assertEqual(hits.count("deploy queue change today"), 1,
                         "the repeated line takes one slot, not one per session")

    def test_a_word_is_not_cut_at_a_letter_outside_ascii(self):
        self.assertEqual(lore.fts_expr("Die Prüfung in src/a.rs?"), '"Die" "Prüfung" "in" "src/a.rs"')
        self.assertEqual(lore.fts_expr("Pru\u0308fung, проверка"), '"Pru\u0308fung" "проверка"')


if __name__ == "__main__":
    unittest.main()
