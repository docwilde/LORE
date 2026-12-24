# SPDX-License-Identifier: AGPL-3.0-only
"""Focused unit tests for the stage kill switches + `lore config set/unset`
(2026-08-22): settings round-trip, LORE_*-only restriction, channel drops in
the review prompt, skill-staging skip, disabled dream. Stdlib only, like the
code under test.

Run: python3 tests/test_config.py
"""

import argparse
import contextlib
import io
import json
import os
import tempfile
import unittest
import unittest.mock
from unittest import mock
import importlib.util
from pathlib import Path

# LORE_ROOT must point away from the real store BEFORE the module executes:
# lore.py reads it at import time into module constants.
os.environ["LORE_ROOT"] = tempfile.mkdtemp(prefix="lore-test-")

_spec = importlib.util.spec_from_file_location(
    "lore", Path(__file__).resolve().parent.parent / "bin" / "lore.py")
lore = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(lore)

SWITCHES = ("LORE_DISABLE_INJECT", "LORE_DISABLE_INDEX", "LORE_DISABLE_REVIEW",
            "LORE_DISABLE_BELIEFS", "LORE_DISABLE_SKILLS", "LORE_STREAM_INDEX")


class StageEnvMixin:
    """Every test starts and ends with no stage switch in the environment —
    stage_disabled() reads os.environ per call, so leakage between tests would
    make outcomes order-dependent."""

    def setUp(self):
        for var in SWITCHES:
            os.environ.pop(var, None)

    tearDown = setUp


class TestConfigSetUnset(StageEnvMixin, unittest.TestCase):
    def setUp(self):
        super().setUp()
        self.tmp = Path(tempfile.mkdtemp(prefix="lore-settings-"))
        self.settings = self.tmp / "settings.json"
        self._orig = lore.claude_settings_path
        lore.claude_settings_path = lambda: self.settings

    def tearDown(self):
        lore.claude_settings_path = self._orig
        super().tearDown()

    def _run(self, var, value):
        out = io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(out):
            rc = lore.config_env_write(var, value)
        return rc, out.getvalue()

    def test_set_creates_file_and_env_block(self):
        rc, _ = self._run("LORE_DISABLE_REVIEW", "1")
        self.assertEqual(rc, 0)
        data = json.loads(self.settings.read_text(encoding="utf-8"))
        self.assertEqual(data["env"]["LORE_DISABLE_REVIEW"], "1")

    def test_generic_config_redacts_sync_secrets(self):
        for var in ("LORE_SYNC_TOKEN", "LORE_SYNC_HMAC_KEY", "LORE_SYNC_PEER_SECRET"):
            value = f"sensitive-{var}"
            rc, out = self._run(var, value)
            self.assertEqual(rc, 0)
            self.assertNotIn(value, out)
            self.assertEqual(json.loads(self.settings.read_text())["env"][var], value)

    def test_only_a_person_sets_or_clears_what_decides_trust(self):
        names = ("LORE_CLAUDE_BIN", "LORE_RS", "LORE_NATIVE_CACHE", "LORE_WRITE_GATE",
                 "LORE_SYNC_URL", "LORE_SYNC_PEER", "LORE_SYNC_PEER_SECRET",
                 "LORE_SYNC_PEER_AUTH", "LORE_SYNC_PEER_ALLOW", "LORE_SYNC_HMAC_KEY",
                 "LORE_SYNC_TOKEN", "LORE_SYNC_AUTH", "LORE_TEAM_URL")

        def run(command, writer, **fields):
            out = io.StringIO()
            with mock.patch.object(lore, "writer_class", return_value=writer), \
                    contextlib.redirect_stdout(out), contextlib.redirect_stderr(out):
                return command(argparse.Namespace(**fields)), out.getvalue()

        for writer in ("interactive", "hook", "detached"):
            for name in names:
                for ccmd, value in (("set", "x"), ("set", ""), ("unset", None)):
                    rc, out = run(lore.cmd_config, writer, ccmd=ccmd, var=name, value=value)
                    self.assertEqual(rc, 1, (writer, name, ccmd))
                    self.assertIn(name, out)
            rc, out = run(lore.cmd_sync_login, writer, token="owned-token")
            self.assertEqual(rc, 1)
            self.assertNotIn("owned-token", out)
        self.assertFalse(self.settings.exists())
        self.assertEqual(run(lore.cmd_config, "interactive", ccmd="set",
                             var="LORE_REFRESH_SECS", value="60")[0], 0)
        self.assertEqual(run(lore.cmd_config, "terminal", ccmd="set",
                             var="LORE_SYNC_URL", value="https://hub.example")[0], 0)
        self.assertEqual(run(lore.cmd_sync_login, "terminal", token="owned-token")[0], 0)
        self.assertEqual(json.loads(self.settings.read_text())["env"], {
            "LORE_REFRESH_SECS": "60", "LORE_SYNC_URL": "https://hub.example",
            "LORE_SYNC_TOKEN": "owned-token"})

    def test_round_trip_preserves_other_keys(self):
        self.settings.write_text(json.dumps(
            {"autoMemoryEnabled": False, "env": {"OTHER": "kept"}}), encoding="utf-8")
        rc, _ = self._run("LORE_DISABLE_BELIEFS", "1")
        self.assertEqual(rc, 0)
        rc, _ = self._run("LORE_DISABLE_BELIEFS", None)  # unset
        self.assertEqual(rc, 0)
        data = json.loads(self.settings.read_text(encoding="utf-8"))
        self.assertNotIn("LORE_DISABLE_BELIEFS", data["env"])
        self.assertEqual(data["env"]["OTHER"], "kept")
        self.assertIs(data["autoMemoryEnabled"], False)

    def test_unset_missing_var_is_a_noop_success(self):
        rc, out = self._run("LORE_DISABLE_INDEX", None)
        self.assertEqual(rc, 0)
        self.assertIn("nothing to do", out)
        self.assertFalse(self.settings.exists())

    def test_non_lore_var_refused(self):
        for var in ("PATH", "ANTHROPIC_API_KEY", "lore_disable_review", "LOREX_Y"):
            rc, out = self._run(var, "1")
            self.assertEqual(rc, 1, var)
            self.assertIn("refusing", out)
        self.assertFalse(self.settings.exists())

    def test_unparseable_settings_never_clobbered(self):
        self.settings.write_text("{not json", encoding="utf-8")
        rc, out = self._run("LORE_DISABLE_REVIEW", "1")
        self.assertEqual(rc, 1)
        self.assertIn("cannot parse", out)
        self.assertEqual(self.settings.read_text(encoding="utf-8"), "{not json")


class TestPromptChannels(StageEnvMixin, unittest.TestCase):
    KW = dict(learned="(none)", user_entries="(empty)", proj_entries="(empty)",
              pending="(none)", skills="(none)", slug="-tmp-proj", digest="U: hi")

    def test_all_on_has_every_channel(self):
        t = lore.review_prompt_template()
        for marker in ('"conclusions":[', '"skills":[', '"skill_outcomes":[',
                       "THE FUMBLE SIGNAL", "derive up to 10 conclusions"):
            self.assertIn(marker, t)
        t.format(**self.KW)  # placeholders all resolvable

    def test_disable_beliefs_drops_conclusions_channel(self):
        os.environ["LORE_DISABLE_BELIEFS"] = "1"
        t = lore.review_prompt_template()
        self.assertNotIn('"conclusions":[', t)
        self.assertNotIn("derive up to 10 conclusions", t)
        self.assertIn('"skills":[', t)  # the other channel stays
        p = t.format(**self.KW)
        self.assertIn('If nothing qualifies output {"memory":[],"skills":[],"skill_outcomes":[]}', p)

    def test_disable_skills_drops_both_skill_channels(self):
        os.environ["LORE_DISABLE_SKILLS"] = "1"
        t = lore.review_prompt_template()
        for marker in ('"skills":[', '"skill_outcomes":[', "THE FUMBLE SIGNAL",
                       "reusable skill", "Installed skills"):
            self.assertNotIn(marker, t)
        self.assertIn('"conclusions":[', t)
        t.format(**self.KW)

    def test_zero_means_on(self):
        os.environ["LORE_DISABLE_BELIEFS"] = "0"
        self.assertFalse(lore.stage_disabled("beliefs"))
        self.assertIn('"conclusions":[', lore.review_prompt_template())


class TestSkillStagingSkip(StageEnvMixin, unittest.TestCase):
    DATA = {"memory": [], "skills": [
        {"name": "test-recipe", "action": "add", "description": "d", "body": "step 1"}]}

    def _pending_kinds(self):
        return [item.get("kind") for _pid, item in lore.load_pending()]

    def _clear_pending(self):
        pdir = lore.ROOT / "pending"
        if pdir.exists():
            for f in pdir.glob("*.json"):
                f.unlink()

    def test_disable_skills_skips_staging_with_log_line(self):
        self._clear_pending()
        os.environ["LORE_DISABLE_SKILLS"] = "1"
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            staged = lore.stage_proposals(dict(self.DATA), "-tmp-proj", "sess-1")
        self.assertEqual(staged, 0)
        self.assertIn("LORE_DISABLE_SKILLS", out.getvalue())
        self.assertNotIn("skill", self._pending_kinds())

    def test_enabled_skills_still_stage(self):
        self._clear_pending()
        staged = lore.stage_proposals(dict(self.DATA), "-tmp-proj", "sess-2")
        self.assertEqual(staged, 1)
        self.assertIn("skill", self._pending_kinds())
        self._clear_pending()


class TestDisabledDream(StageEnvMixin, unittest.TestCase):
    def test_dream_exits_early_with_notice(self):
        os.environ["LORE_DISABLE_BELIEFS"] = "1"
        conn = lore.db_connect()
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            rc = lore.dream_run(conn, "-tmp-proj")
        self.assertEqual(rc, 0)
        self.assertIn("LORE_DISABLE_BELIEFS", out.getvalue())
        self.assertIn("dream skipped", out.getvalue())


class TestStageRows(StageEnvMixin, unittest.TestCase):
    def setUp(self):
        super().setUp()
        self.tmp = Path(tempfile.mkdtemp(prefix="lore-settings-"))
        self._orig = lore.claude_settings_path
        lore.claude_settings_path = lambda: self.tmp / "settings.json"

    def tearDown(self):
        lore.claude_settings_path = self._orig
        super().tearDown()

    def test_default_states(self):
        states = {stage: state for stage, _var, state in lore.stage_rows()}
        self.assertEqual(states, {"inject": "on", "index": "on", "review": "on",
                                  "beliefs": "on", "skills": "on", "consult": "off",
                                  "graph-context (experimental)": "off",
                                  "streaming": "off"})

    def test_every_opt_in_stage_defaults_off_and_appears_in_the_table(self):
        """An opt-in stage that never showed in the table would be a switch
        nobody could find."""
        states = {stage: state for stage, _var, state in lore.stage_rows()}
        for stage in lore.OPT_IN_STAGES:
            self.assertIn(stage, states)
            self.assertEqual(states[stage], "off", f"{stage} is on by default")

    def test_settings_value_wins_for_display(self):
        (self.tmp / "settings.json").write_text(
            json.dumps({"env": {"LORE_DISABLE_INJECT": "1", "LORE_STREAM_INDEX": "1"}}),
            encoding="utf-8")
        states = {stage: state for stage, _var, state in lore.stage_rows()}
        self.assertEqual(states["inject"], "off")
        self.assertEqual(states["streaming"], "on")


class TestMemoryCaps(unittest.TestCase):
    """The caps are the one setting a user feels every session: too low and
    consolidation deletes signal, too high and every prompt carries dead
    weight. A silent drift in the default is worth a test."""

    def test_user_cap_default(self):
        self.assertEqual(lore.USER_CAP, 9000)

    def test_caps_read_the_environment(self):
        """Each cap is env-overridable, so a store that outgrows the default
        does not need a fork. The caps are read at import, so this reloads the
        module under a patched environment rather than reading os.environ —
        a sibling test that sets a cap would otherwise decide the outcome."""
        import importlib
        import lore_core.config as cfg
        for var, attr in (("LORE_USER_CAP", "USER_CAP"),
                          ("LORE_MEMORY_CAP", "MEMORY_CAP"),
                          ("LORE_FILEMAP_CAP", "FILEMAP_CAP")):
            with self.subTest(var=var):
                with unittest.mock.patch.dict(os.environ, {var: "1234"}):
                    self.assertEqual(getattr(importlib.reload(cfg), attr), 1234)
        importlib.reload(cfg)


class TestSkillsDirDefault(unittest.TestCase):
    """Defect: SKILLS_DIR ignored LORE_ROOT entirely -- it always read
    LORE_SKILLS_DIR or fell straight back to the real ~/.claude/skills, so
    an import into a SCRATCH LORE_ROOT (built to diagnose a sync bug, say)
    wrote its skills into the operator's real ~/.claude/skills anyway.
    Fixed: the DEFAULT root still installs to ~/.claude/skills -- Claude
    Code only ever reads that path, so the ordinary install must keep
    landing there -- but any OTHER root installs under itself, unless
    LORE_SKILLS_DIR names an explicit override, which wins either way (see
    docs/manual.md's table)."""

    def _skills_dir_for(self, root_value: "str | None") -> "tuple[Path, Path]":
        """(ROOT, SKILLS_DIR) `lore_core.config` computes at import time when
        LORE_ROOT is `root_value` (None = unset -- the true default, not
        this test FILE's own top-level override) and LORE_SKILLS_DIR is
        unset. Reloads the module under a patched environment and restores
        both immediately, capturing the two values in between -- returning
        the module itself would be reloaded (and so re-mutated) again by
        the restore before the caller ever saw it."""
        import importlib
        import lore_core.config as cfg
        saved = os.environ.copy()
        try:
            os.environ.pop("LORE_SKILLS_DIR", None)
            if root_value is None:
                os.environ.pop("LORE_ROOT", None)
            else:
                os.environ["LORE_ROOT"] = root_value
            importlib.reload(cfg)
            return cfg.ROOT, cfg.SKILLS_DIR
        finally:
            os.environ.clear()
            os.environ.update(saved)
            importlib.reload(cfg)

    def test_default_root_keeps_installing_to_home_skills(self):
        root, skills = self._skills_dir_for(None)
        self.assertEqual(root, Path.home() / ".claude" / "lore")
        self.assertEqual(skills, Path.home() / ".claude" / "skills")

    def test_custom_root_never_touches_home_skills(self):
        custom = tempfile.mkdtemp(prefix="lore-custom-root-")
        root, skills = self._skills_dir_for(custom)
        self.assertEqual(root, Path(custom))
        self.assertEqual(skills, Path(custom) / "skills")
        self.assertNotEqual(skills, Path.home() / ".claude" / "skills")

    def test_explicit_skills_dir_overrides_a_custom_root(self):
        custom_root = tempfile.mkdtemp(prefix="lore-custom-root-")
        explicit = tempfile.mkdtemp(prefix="lore-explicit-skills-")
        import importlib
        import lore_core.config as cfg
        saved = os.environ.copy()
        try:
            os.environ["LORE_ROOT"] = custom_root
            os.environ["LORE_SKILLS_DIR"] = explicit
            importlib.reload(cfg)
            self.assertEqual(cfg.SKILLS_DIR, Path(explicit))
        finally:
            os.environ.clear()
            os.environ.update(saved)
            importlib.reload(cfg)

    def test_explicit_skills_dir_overrides_the_default_root_too(self):
        """The override was never in question under the default root -- this
        pins that the fix did not narrow it to only the custom-root case."""
        explicit = tempfile.mkdtemp(prefix="lore-explicit-skills-")
        import importlib
        import lore_core.config as cfg
        saved = os.environ.copy()
        try:
            os.environ.pop("LORE_ROOT", None)
            os.environ["LORE_SKILLS_DIR"] = explicit
            importlib.reload(cfg)
            self.assertEqual(cfg.SKILLS_DIR, Path(explicit))
        finally:
            os.environ.clear()
            os.environ.update(saved)
            importlib.reload(cfg)


if __name__ == "__main__":
    unittest.main(verbosity=2)
