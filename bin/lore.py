#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only
"""lore — Hermes-pattern memory for Claude Code.

Three tiers, after the Hermes Agent memory architecture:

1. Curated core memory: two hard-capped markdown files (USER.md, global;
   MEMORY.md, per project) injected into context at session start as a frozen
   snapshot. The agent maintains them with add/replace/remove; a write past
   the cap fails and lists the entries so the agent consolidates first.
2. Session search: every Claude Code transcript indexed into SQLite FTS5,
   searched on demand. No embeddings, no LLM calls.
3. Background review: on SessionEnd a detached worker runs `claude --bare -p`
   on a digest of the session and STAGES memory/skill proposals in pending/.
   Nothing is applied without approval.

Stdlib only. State lives under LORE_ROOT (default ~/.claude/lore).
"""

# THIN CLI SHIM (2026-08-22, Phase 1 slice 1 of the lore-tui plan): the actual
# logic lives in lore_core/, a package that is a sibling of this bin/
# directory, importable on its own by the future lore-tui daemon and by this
# CLI alike -- one source of truth. This file wires argparse to lore_core's
# cmd_* functions and keeps only what stays here on purpose:
#
# - cmd_status, cmd_doctor, cmd_teardown, cmd_reset, render_export, main(),
#   and the settings.json helpers (claude_settings_path, settings_env,
#   stage_rows, config_env_write, cmd_config) — cross-cutting commands that
#   do not belong to one lore_core subsystem, kept together with the
#   argparse wiring they serve.
# - claude_settings_path in particular MUST stay defined in this file rather
#   than move into lore_core: tests monkeypatch it as
#   `lore.claude_settings_path = ...` after loading this file via importlib,
#   relying on config_env_write / stage_rows resolving the name from THIS
#   module's globals at call time. Python resolves a function's globals from
#   the module it was DEFINED in, not the module that happens to hold a
#   reference to it -- so if claude_settings_path lived in lore_core
#   instead, the monkeypatch would only ever rebind this file's copy of the
#   name and config_env_write would keep reading the real
#   ~/.claude/settings.json regardless. Keeping the whole small
#   settings-file cluster here is what makes that monkeypatch work
#   byte-identically to the pre-extraction file.
#
# This note (and the docstring above it) is NOT purely cosmetic: `lore -h`
# prints __doc__ verbatim via argparse's `description=__doc__`, so the
# docstring above is kept byte-identical to the pre-extraction file and this
# implementation note lives in a plain comment instead, out of __doc__'s
# reach.

import argparse
import json
import os
import re
import sqlite3
import sys
from pathlib import Path

# PRIVATE BY DEFAULT, set before lore_core is imported and therefore before
# anything this process creates. Nothing in this tree ever called umask or
# chmod, so under the ordinary umask 022 every file lore wrote was 0644 and
# every directory 0755: state.db (every indexed transcript and belief),
# USER.md, the staged proposals, and `~/.claude/settings.json` -- which holds
# LORE_SYNC_TOKEN and LORE_SYNC_HMAC_KEY in cleartext. Any other user on the
# box could read a machine's curated memory and the secret that decides which
# ops every machine of the account will apply.
#
# Here rather than in `main()` because the hooks, the detached review worker
# and the detached sync pull all re-enter through this file, and because
# importing lore_core can itself create ROOT. `config.private_dir` /
# `private_file` are the belt to this pair of braces: they fix paths that
# already exist, and cover a consumer (DOXA's daemon) that imports lore_core
# without ever running this file.
os.umask(0o077)

# TEST-ISOLATION HAZARD: lore_core reads LORE_ROOT / LORE_SKILLS_DIR /
# LORE_PROJECTS_DIR / etc. into module-level constants at import time, same
# as this file always has. The test suite execs THIS file fresh, once per
# test module, via importlib.util.module_from_spec + exec_module, setting a
# new LORE_ROOT (etc.) in os.environ right before each exec -- which only
# produces a correspondingly fresh lore_core constant if lore_core itself is
# re-executed too. Since pytest runs every test file in one process, a plain
# `import lore_core` here would hit sys.modules on the second and later execs
# of this file and silently hand back the FIRST test module's environment.
# Purging any previously loaded lore_core.* modules before importing forces a
# fresh read of the environment every time this file runs, matching the
# monolithic file's always-fresh-exec behavior byte for byte. The lore-tui
# daemon, which imports lore_core directly and never re-execs this file, is
# unaffected -- it gets normal single-import caching.
_REPO_ROOT = Path(__file__).resolve().parent.parent
if str(_REPO_ROOT) not in sys.path:
    sys.path.insert(0, str(_REPO_ROOT))
for _mod_name in [n for n in sys.modules if n == "lore_core" or n.startswith("lore_core.")]:
    del sys.modules[_mod_name]

from lore_core import *  # noqa: F401,F403 -- re-exports the full public surface


def cmd_status(args) -> int:
    slug = project_slug(args.cwd or os.getcwd())
    user_entries = read_entries(memory_path("user", slug))
    proj_entries = read_entries(memory_path("project", slug))
    print(f"root:            {ROOT}")
    print(f"user memory:     {len(user_entries)} entries, {usage_line(user_entries, USER_CAP)}")
    print(f"project memory:  {len(proj_entries)} entries, {usage_line(proj_entries, MEMORY_CAP)}  [{slug}]")
    host = this_machine()
    mach_entries = read_entries(memory_path("machine", host))
    others = [m for m in known_machines() if m != host]
    if mach_entries or others:
        extra = f" (+{len(others)} other host{'s' if len(others) != 1 else ''} on file)" if others else ""
        print(f"machine memory:  {len(mach_entries)} entries,"
              f" {usage_line(mach_entries, MACHINE_CAP)}  [{host}]{extra}")
    print(f"pending:         {len(load_pending())}")
    for w in live_workers():
        print(f"worker:          reviewing session {w['session_id']} since {w['started']} (pid {w['pid']})")
    conn = db_connect()
    n_sessions = conn.execute("SELECT count(*) FROM sessions").fetchone()[0]
    n_msgs = conn.execute("SELECT count(*) FROM msg").fetchone()[0]
    print(f"session index:   {n_sessions} sessions, {n_msgs} messages")
    n_active = conn.execute("SELECT count(*) FROM beliefs WHERE status = 'active'").fetchone()[0]
    n_dormant = conn.execute("SELECT count(*) FROM beliefs WHERE status = 'dormant'").fetchone()[0]
    n_total = conn.execute("SELECT count(*) FROM beliefs").fetchone()[0]
    n_um = conn.execute("SELECT count(*) FROM beliefs WHERE status='active' AND subject='user-model'").fetchone()[0]
    print(f"belief store:    {n_active} active ({n_um} user-model / {n_active - n_um} world) / {n_dormant} dormant / {n_total} total")
    print(f"models:          deriver={DERIVER_MODEL} dreamer={DREAMER_MODEL}"
          f" dialectic={DIALECTIC_MODEL or '(session default)'}"
          f"  (claude: {find_claude() or 'NOT FOUND'})")
    usage = load_skill_usage()
    learned = learned_skills()
    if learned:
        uses = "; ".join(f"{n} ({skill_record(usage.get(n, {}))})" for n in sorted(learned))
        print(f"learned skills:  {uses}")
    return 0


def cmd_sync_status(args) -> int:
    """`lore sync status` (sync spec PR 3/PR 4, docs/plans/sync.md "The
    client"): machine identity, unpushed op count, which classes are on/off,
    what the apply engine is holding back, the CONFLICTS a human has to
    settle, and the per-peer cursors -- everything the local op log can report
    on its own, with no network call. Transport (push/pull/bootstrap/login) is
    PR 5's job."""
    conn = db_connect()
    machine_id, label = get_or_create_machine(conn)
    conn.commit()
    print(f"machine:      {machine_id}  [{label}]")
    print(f"sync:         {'OFF (LORE_DISABLE_SYNC)' if sync_disabled() else 'on'}")
    enabled = sync_classes()
    classes = ", ".join(
        f"{name}={'on' if name in enabled else 'off'}"
        for name in DEFAULT_SYNC_CLASSES.split(",")
    )
    print(f"classes:      {classes}")
    print(f"unpushed ops: {unpushed_op_count(conn, machine_id)}")
    # sync spec PR 4. `waiting` is ops held at applied=0 for a dependency that
    # has not arrived (an edge naming a belief uid this store has not seen);
    # they retry after the next pull and need no action. `unverified` is the
    # containment count -- ops whose MAC was missing or wrong, staged as
    # pending proposals and applied by nothing but a human.
    waiting, unverified = deferred_op_count(conn), unverified_op_count(conn)
    quarantined = quarantined_op_count(conn)
    failed = failed_op_count(conn)
    if waiting:
        print(f"waiting:      {waiting} op(s) held for a missing dependency"
              " (retried after the next pull)")
    if unverified:
        print(f"unverified:   {unverified} op(s) staged, NOT applied —"
              " review with `lore pending`")
    if quarantined:
        print(f"quarantined:  {quarantined} belief op(s) missing a"
              " required UID reference — preserved, NOT applied or retried")
    # The terminal state per-op isolation writes: verified, of a class this
    # build implements, and the applier refused or raised. Nothing retries
    # these and nothing stages them, so this line is the only place they are
    # ever mentioned again.
    if failed:
        print(f"failed:       {failed} op(s) verified but not applicable —"
              " the reason was printed by the pull that received them")
    # sync.md memory/filemap rule 1: the same entry replaced on two machines.
    # Both wordings are kept and neither is auto-chosen, so the pair stays
    # here until a human removes one -- this is the write the gate exists to
    # keep human, and a model is never asked to pick.
    conflicts = conflict_rows(conn)
    if conflicts:
        print(f"conflicts:    {len(conflicts)} — the same entry was replaced on two"
              " machines; both wordings were kept, remove one by hand")
        for kind, bucket, a_text, b_text, _created in conflicts:
            print(f"  [{kind} {bucket}]")
            print(f"    A: {a_text}")
            print(f"    B: {b_text}")
    else:
        print("conflicts:    none")
    configured = peer_specs()
    if configured:
        print(f"peers:        {', '.join(configured)}  (direct, Transport B)")
    peers = peer_rows(conn)
    if not peers:
        if not configured:
            print("peers:        none configured")
        return 0
    max_seq = conn.execute(
        "SELECT coalesce(max(seq), 0) FROM sync_ops WHERE machine_id = ?"
        " AND applied != 2", (machine_id,)
    ).fetchone()[0]
    for peer, pushed_seq, cursor, last_push, last_pull, last_error in peers:
        error = f"  ERROR: {last_error}" if last_error else ""
        if peer.startswith(PEER_PREFIX):
            # Transport B has no push (docs/sync-protocol.md S7): both
            # directions happen as each side pulls. Printing a push cursor for
            # a peer would be printing a zero that can never move and reading
            # it as "nothing has been sent yet".
            print(f"peer {peer_label(peer)} (direct):  pulled_cursor="
                  f"{cursor or '-'} last_pull={last_pull or '-'}" + error)
            continue
        behind = max(0, max_seq - pushed_seq)
        print(f"peer {peer}:   pushed_seq={pushed_seq} ({behind} behind)"
              f" pulled_cursor={cursor or '-'}"
              f" last_push={last_push or '-'} last_pull={last_pull or '-'}"
              + error)
    return 0


def claude_settings_path() -> Path:
    """~/.claude/settings.json — one accessor, so tests can point it elsewhere."""
    return Path.home() / ".claude" / "settings.json"


def settings_env() -> dict:
    """The "env" block of settings.json; {} when absent or unparseable."""
    try:
        settings = json.loads(claude_settings_path().read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError):
        return {}
    env = settings.get("env") if isinstance(settings, dict) else None
    return env if isinstance(env, dict) else {}


def stage_rows() -> list[tuple[str, str, str]]:
    """(stage, switch, on/off) for the config table.

    settings.json wins over the inherited process environment: it is where
    `config set`/`unset` write, and the confirm-after-apply flow in
    /lore:config re-runs this right after writing — the process env lags until
    the next session either way. The switches themselves (stage_disabled) read
    only the process env, which is what the hooks actually inherit.
    """
    env = settings_env()

    def val(var: str) -> str:
        return str(env[var]) if var in env else os.environ.get(var, "")

    rows = [(stage, var, "off" if val(var) not in ("", "0") else "on")
            for stage, var in STAGE_SWITCHES.items()]
    # Opt-IN stages: on only when explicitly "1".
    for stage, var in OPT_IN_STAGES.items():
        rows.append((stage, var, "on" if val(var) == "1" else "off"))
    rows.append(("streaming", "LORE_STREAM_INDEX",
                 "on" if val("LORE_STREAM_INDEX") == "1" else "off"))
    return rows


def config_env_write(var: str, value: "str | None", *, secret: bool = False) -> int:
    """set (value) / unset (None) one LORE_* variable in settings.json "env".

    Teardown's settings-edit pattern: parse, refuse to write over JSON that
    does not parse, preserve every other key, indent=2 + trailing newline.
    Only LORE_* is accepted — this command manages lore's own knobs, not the
    user's environment at large.

    `secret` keeps the VALUE out of the success line (sync spec PR 5): `lore
    sync login <token>` writes a bearer credential through this path, and a
    confirmation that echoes it puts the token in the scrollback, the
    terminal's history file and every pasted bug report. The variable name is
    still printed — what was written is not the secret, the value is.
    """
    if not re.fullmatch(r"LORE_[A-Z0-9_]+", var):
        print(f"refusing: {var!r} is not a LORE_* variable — only lore's own"
              " switches are managed here.", file=sys.stderr)
        return 1
    # The generic config command reaches this helper too. Redaction must be
    # decided by the credential's name, not by which command called us.
    secret = secret or var in {"LORE_SYNC_TOKEN", "LORE_SYNC_HMAC_KEY",
                               "LORE_SYNC_PEER_SECRET"}
    path = claude_settings_path()
    settings: dict = {}
    if path.exists():
        try:
            settings = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError):
            print(f"cannot parse {path} — fix it by hand first; nothing written.",
                  file=sys.stderr)
            return 1
    if not isinstance(settings, dict):
        print(f"{path} is not a JSON object — fix it by hand; nothing written.",
              file=sys.stderr)
        return 1
    env = settings.setdefault("env", {})
    if not isinstance(env, dict):
        print(f'"env" in {path} is not an object — fix it by hand; nothing written.',
              file=sys.stderr)
        return 1
    if value is None:
        if var not in env:
            print(f"{var} is not set in {path} — nothing to do.")
            return 0
        del env[var]
        action = f"removed {var}"
    else:
        env[var] = value
        action = f"set {var} (value not shown)" if secret else f"set {var}={value}"
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(settings, indent=2) + "\n", encoding="utf-8")
    # 0600 explicitly, not merely by umask: this is the file `lore sync login`
    # writes a bearer token into and `lore config set LORE_SYNC_HMAC_KEY`
    # writes the shared integrity key into, and it may well predate the umask
    # above with a 0644 already on it.
    private_file(path)
    print(f"{action} in {path} — hook-read switches apply from the next hook"
          " fire of a session started with it; restart to refresh everything.")
    return 0


def person_only(var: str) -> bool:
    """Settings that name a program LORE starts, open the write gate, or say
    who gets this machine's memory and whose operations it applies. The native
    carrier has the same list (`person_only` in standalone.rs)."""
    return (var.endswith("_BIN") or var.startswith("LORE_TEAM_")
            or var in ("LORE_RS", "LORE_NATIVE_CACHE", "LORE_WRITE_GATE",
                       "LORE_SYNC_URL", "LORE_SYNC_AUTH", "LORE_SYNC_TOKEN",
                       "LORE_SYNC_HMAC_KEY", "LORE_SYNC_PEER", "LORE_SYNC_PEER_SECRET",
                       "LORE_SYNC_PEER_AUTH", "LORE_SYNC_PEER_ALLOW"))


def refused_to_agent(var: str) -> bool:
    if not person_only(var) or writer_class() == WRITER_TERMINAL:
        return False
    print(f"only a person can change {var}: run this in your own terminal",
          file=sys.stderr)
    return True


# Every class the op log knows, in the order `lore sync classes` prints them:
# the six that are on by default (sync_oplog.DEFAULT_SYNC_CLASSES) and the
# four sync.md's Configuration table lists as opt-in.
SYNC_OPT_IN_CLASSES = ("transcripts", "tabsets", "worktrees", "skill_usage")


def cmd_sync_login(args) -> int:
    """`lore sync login <token>`: store this machine's bearer token through the
    same settings.json "env" path as `lore config set` (sync.md "Open
    decisions" #4 — "the existing mechanism, and the one a sandbox can
    populate from its own environment").

    The token never reaches stdout: config_env_write is called with
    secret=True, and the only thing printed about it is that it was written.
    """
    token = (args.token or "").strip()
    if not token:
        print("sync login: no token given — `lore sync login <token>`",
              file=sys.stderr)
        return 1
    if refused_to_agent("LORE_SYNC_TOKEN"):
        return 1
    rc = config_env_write("LORE_SYNC_TOKEN", token, secret=True)
    if rc:
        return rc
    env = settings_env()
    url = env.get("LORE_SYNC_URL") or os.environ.get("LORE_SYNC_URL", "")
    if not url:
        print("no hub URL yet — `lore config set LORE_SYNC_URL"
              " https://hub.example` before the first `lore sync`.")
    else:
        print(f"hub: {url}  (check it with `lore sync status`)")
    return 0


def cmd_sync_classes(args) -> int:
    """`lore sync classes [+class|-class ...]`: show or edit LORE_SYNC_CLASSES.

    With no argument it prints the effective set, settings.json winning over
    the inherited process environment — the same precedence stage_rows uses,
    and for the same reason: settings.json is where this command writes, and
    the process env lags until the next session.

    A class name that is not one of the ten is refused rather than written:
    LORE_SYNC_CLASSES is an allow-list, so a typo in it does not fail loudly
    at sync time, it silently stops a whole class from ever travelling.
    """
    known = list(DEFAULT_SYNC_CLASSES.split(",")) + list(SYNC_OPT_IN_CLASSES)
    env = settings_env()
    raw = env.get("LORE_SYNC_CLASSES", os.environ.get("LORE_SYNC_CLASSES",
                                                      DEFAULT_SYNC_CLASSES))
    current = [c.strip() for c in str(raw).split(",") if c.strip()]
    changes = list(getattr(args, "changes", None) or [])
    if changes:
        wanted = list(current)
        for change in changes:
            if change[:1] not in ("+", "-") or not change[1:]:
                print(f"sync classes: {change!r} is not +class or -class",
                      file=sys.stderr)
                return 1
            name = change[1:]
            if name not in known:
                print(f"sync classes: unknown class {name!r} — known classes are"
                      f" {', '.join(known)}", file=sys.stderr)
                return 1
            if change[0] == "+" and name not in wanted:
                wanted.append(name)
            elif change[0] == "-" and name in wanted:
                wanted.remove(name)
        ordered = [c for c in known if c in wanted]
        rc = config_env_write("LORE_SYNC_CLASSES", ",".join(ordered))
        if rc:
            return rc
        current = ordered
    for name in known:
        state = "on" if name in current else "off"
        note = "  (opt-in)" if name in SYNC_OPT_IN_CLASSES else ""
        print(f"  {name:<12} {state}{note}")
    print("edit: lore sync classes +transcripts -sessions")
    return 0


def cmd_config(args) -> int:
    ccmd = getattr(args, "ccmd", None)
    if ccmd in ("set", "unset") and refused_to_agent(args.var):
        return 1
    if ccmd == "set":
        return config_env_write(args.var, args.value)
    if ccmd == "unset":
        return config_env_write(args.var, None)
    cfg = {
        "root": str(ROOT),
        "caps": {"user": USER_CAP, "project": MEMORY_CAP},
        "models": {
            "deriver": DERIVER_MODEL,
            "dreamer": DREAMER_MODEL,
            "dialectic": DIALECTIC_MODEL or None,
        },
        "review_min_messages": REVIEW_MIN_MESSAGES,
        "skills_dir": str(SKILLS_DIR),
        "claude_bin": find_claude(),
        "stages": {stage: state for stage, _var, state in stage_rows()},
    }
    if args.json:
        print(json.dumps(cfg, indent=2))
    else:
        for role, model in cfg["models"].items():
            print(f"{role}: {model or '(session default)'}")
        print(f"caps: user={USER_CAP} project={MEMORY_CAP}")
        print(f"root: {ROOT}   skills: {SKILLS_DIR}")
        print()
        print(f"{'stage':<10} {'switch':<21} state")
        for stage, var, state in stage_rows():
            print(f"{stage:<10} {var:<21} {state}")
        print('toggle: lore config set <VAR> 1 | lore config unset <VAR>'
              " (writes settings.json \"env\")")
    return 0


def cmd_doctor(args) -> int:
    ok = True
    cwd = args.cwd or os.getcwd()
    slug = project_slug(cwd)
    key = project_key(cwd)
    print(f"ok    project: {slug}  [key: {key}]")
    try:
        sqlite3.connect(":memory:").execute("CREATE VIRTUAL TABLE t USING fts5(x)")
        print("ok    sqlite FTS5")
    except sqlite3.OperationalError:
        print("FAIL  sqlite FTS5 missing — session search will not work")
        ok = False
    claude = find_claude()
    print(f"{'ok   ' if claude else 'FAIL '} claude binary: {claude or 'not on PATH (set LORE_CLAUDE_BIN)'}")
    ok = ok and bool(claude)
    print(f"{'ok   ' if PROJECTS_DIR.exists() else 'warn '} transcripts dir: {PROJECTS_DIR}")
    settings = Path.home() / ".claude" / "settings.json"
    auto_mem = None
    if settings.exists():
        try:
            auto_mem = json.loads(settings.read_text(encoding="utf-8")).get("autoMemoryEnabled")
        except (json.JSONDecodeError, OSError):
            pass
    if auto_mem is False or os.environ.get("CLAUDE_CODE_DISABLE_AUTO_MEMORY"):
        print("ok    built-in auto-memory disabled")
    else:
        print('warn  built-in auto-memory still active — lore replaces it; set'
              ' {"autoMemoryEnabled": false} in ~/.claude/settings.json')
    interval = refresh_interval()
    from lore_core.context import refresh_on_change, review_interval
    if refresh_on_change():
        extra = f" + periodic floor every {interval}s" if interval else ""
        print(f"ok    mid-session refresh: on change, every prompt{extra}")
    elif interval:
        print(f"ok    mid-session refresh: every {interval}s (LORE_REFRESH_SECS)")
    else:
        print('off   mid-session refresh — memory approved mid-session reaches the model'
              ' next session. Set LORE_REFRESH_SECS (e.g. "1800") in the "env" block of'
              " ~/.claude/settings.json to re-inject it sooner.")
    rint = review_interval()
    if rint:
        print(f"ok    mid-session deriver: at most every {rint}s (LORE_REVIEW_SECS), incremental")
    else:
        print('off   mid-session deriver — reviews fire at SessionEnd/PreCompact only.'
              ' Set LORE_REVIEW_SECS (e.g. "3600") for an hourly incremental review.')
    # BELIEF GRAPH. A fresh install has an empty one and nothing else says so:
    # the structural edges are one free command away and the asserted ones one
    # cheap call, but neither happens on its own, so a store can sit for weeks
    # with a graph nobody knew was empty.
    try:
        conn = db_connect()
        n_active = conn.execute(
            "SELECT count(*) FROM beliefs WHERE status = 'active'").fetchone()[0]
        n_edges = conn.execute("SELECT count(*) FROM belief_edges").fetchone()[0]
        n_asserted = conn.execute(
            "SELECT count(*) FROM belief_edges WHERE source = 'derived'").fetchone()[0]
        pending_sup = conn.execute(
            "SELECT count(*) FROM beliefs b WHERE b.superseded_by IS NOT NULL"
            " AND NOT EXISTS (SELECT 1 FROM belief_edges e WHERE e.src = b.id"
            "                 AND e.dst = b.superseded_by AND e.rel = 'supersedes')"
        ).fetchone()[0]
        if n_active < 2:
            print(f"ok    belief graph: {n_active} active belief(s) — nothing to relate yet")
        elif not n_edges:
            print(f"off   belief graph: 0 edges over {n_active} beliefs."
                  " Free: `lore graph backfill` (structural, no model call)."
                  " Then `lore graph derive --dry-run` to price the asserted verbs.")
        else:
            print(f"ok    belief graph: {n_edges} stored edge(s) over {n_active} beliefs,"
                  f" {n_asserted} asserted")
            if pending_sup:
                print(f"warn  belief graph: {pending_sup} superseded belief(s) have no"
                      " `supersedes` edge — run `lore graph backfill` (free)")
            if not n_asserted:
                print("off   belief graph: no asserted relations."
                      " `lore graph derive --dry-run` prices one pass over the store;"
                      " it reads no transcript.")
    except sqlite3.Error as e:
        print(f"warn  belief graph: could not be read ({e})")
    return 0 if ok else 1


def render_export(scope: str, slug: str, entries: list[str]) -> str:
    """One curated scope file in the built-in auto-memory topic-file shape:
    frontmatter (name, description, metadata.type) + the entries as bullets.

    ISSUE #41: a machine export is named for its host as well as its scope --
    a fleet's worth of machine files all called `lore-export-machine.md` would
    overwrite each other, and the host is the only thing that tells them
    apart."""
    desc = f"Curated lore {scope} memory exported by `lore teardown`"
    name = f"lore-export-{scope}"
    if scope == "project":
        desc += f" ({slug})"
    elif scope == "machine":
        desc += f" (host {slug})"
        name += f"-{slug}"
    return (
        "---\n"
        f"name: {name}\n"
        f"description: {desc}\n"
        "metadata:\n"
        f"  type: {scope}\n"
        "---\n\n"
        + render_entries(entries)
    )


# The permission rules `lore setup` adds, so that Claude Code runs everyday
# `lore` commands without asking, and the one rule of earlier versions. The
# native carrier has the same list in rust/lore-core/src/permissions.json.
SETUP_PERMISSIONS = ("Bash(*/plugins/*/bin/lore *)", "Bash(lore pending)") + tuple(
    f"Bash(lore {command} *)" for command in (
        "memory show", "memory entries", "memory list", "memory usage", "memory review",
        "memory add", "memory replace", "memory remove", "memory move",
        "filemap show", "filemap add", "filemap replace", "filemap remove",
        "belief list", "belief search", "belief show", "belief review", "belief edges",
        "belief add", "belief retract", "search", "session", "ask", "status", "doctor",
        "pending list", "pending page", "pending show"))


def cmd_teardown(args) -> int:
    """Hand memory back to the built-in system; leave nothing load-bearing behind.

    The reverse of setup, in the same order setup wired things: (a) every
    non-empty curated scope file becomes a lore-export-<scope>.md in that
    project's built-in auto-memory dir (user scope files under the CURRENT
    project — built-in memory has no global tier to receive it), with a pointer
    appended to an existing MEMORY.md so the next session actually finds it;
    (b) autoMemoryEnabled goes back to true and the LORE_* env keys and the
    permission rules setup added disappear from ~/.claude/settings.json; (c) what stays on disk is printed
    with the one-liner to remove it — deleting state.db is the user's call,
    never this command's. Idempotent: exports overwrite their own previous
    output, the pointer appends once, settings writes are skipped when already
    in the target state.
    """
    dry = "would " if args.dry_run else ""
    slug = project_slug(args.cwd or os.getcwd())

    # (a) exports: user scope -> current project's memory dir; each project
    # scope -> its own slug's memory dir.
    exports: list[tuple[str, str, Path, list[str]]] = []
    user_entries = read_entries(ROOT / "USER.md")
    if user_entries:
        exports.append(("user", slug,
                        PROJECTS_DIR / slug / "memory" / "lore-export-user.md", user_entries))
    proj_root = ROOT / "projects"
    if proj_root.exists():
        for d in sorted(p for p in proj_root.iterdir() if p.is_dir()):
            entries = read_entries(d / "MEMORY.md")
            if entries:
                exports.append(("project", d.name,
                                PROJECTS_DIR / d.name / "memory" / "lore-export-project.md",
                                entries))
    # ISSUE #41: machine memory goes back too. Teardown's contract is "leave
    # nothing load-bearing behind" -- a scope it silently skipped would be
    # deleted with the store. Every host on file, not just this one: they are
    # all facts this store holds and none of them is reproducible from a log
    # (machine memory does not sync -- see memory._append_memory_op).
    for host in known_machines():
        entries = read_entries(memory_path("machine", host))
        if entries:
            exports.append(("machine", host,
                            PROJECTS_DIR / slug / "memory"
                            / f"lore-export-machine-{host}.md", entries))
    if not exports:
        print("no curated entries to export.")
    for scope, target_slug, target, entries in exports:
        print(f"{dry}export {len(entries)} {scope} entr{'y' if len(entries) == 1 else 'ies'}"
              f" -> {target}")
        if not args.dry_run:
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(render_export(scope, target_slug, entries), encoding="utf-8")
        memory_md = target.parent / "MEMORY.md"
        pointer = (f"- [lore export ({scope})]({target.name}) — curated lore memory"
                   " returned by `lore teardown`")
        if memory_md.exists():
            try:
                present = pointer in memory_md.read_text(encoding="utf-8")
            except OSError:
                present = True  # unreadable: do not guess, do not append
            if not present:
                print(f"{dry}append pointer to {memory_md}")
                if not args.dry_run:
                    with memory_md.open("a", encoding="utf-8") as fh:
                        fh.write(f"\n{pointer}\n")

    # (b) settings: re-enable built-in auto-memory, drop the LORE_* env keys.
    settings_path = Path.home() / ".claude" / "settings.json"
    settings = None
    if settings_path.exists():
        try:
            settings = json.loads(settings_path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError):
            print(f"warn: cannot parse {settings_path} — fix it by hand:"
                  ' set {"autoMemoryEnabled": true}, remove LORE_* from "env".')
    if isinstance(settings, dict):
        env = settings.get("env") if isinstance(settings.get("env"), dict) else {}
        lore_keys = sorted(k for k in env if k.startswith("LORE_"))
        permissions = settings.get("permissions")
        allow = permissions.get("allow") if isinstance(permissions, dict) else None
        rules = [rule for rule in allow if rule in SETUP_PERMISSIONS] \
            if isinstance(allow, list) else []
        needs_flip = settings.get("autoMemoryEnabled") is not True
        if needs_flip:
            print(f"{dry}set autoMemoryEnabled: true in {settings_path}")
        for k in lore_keys:
            print(f"{dry}remove env.{k} from {settings_path}")
        if rules:
            print(f"{dry}remove {len(rules)} lore permission rule(s) from {settings_path}")
        if not args.dry_run and (needs_flip or lore_keys or rules):
            settings["autoMemoryEnabled"] = True
            if rules:
                permissions["allow"] = [rule for rule in allow if rule not in rules]
            for k in lore_keys:
                del settings["env"][k]
            settings_path.write_text(json.dumps(settings, indent=2) + "\n", encoding="utf-8")
    elif settings is None and not settings_path.exists():
        print(f"no {settings_path} — nothing to flip.")

    # (c) what stays, and how to be rid of it.
    print("\nleft in place (lore never deletes data it derived):")
    print(f"  session index + beliefs: {ROOT / 'state.db'}")
    print(f"  curated files, pending/, logs: {ROOT}")
    print(f"  delete everything: rm -rf {ROOT}")
    if args.dry_run:
        print("\n(dry run — nothing was written)")
    return 0


def cmd_reset(args) -> int:
    """Drop derived state and recreate it empty. Curated memory files are
    markdown under LORE_ROOT, not rows in state.db — no flag here touches them."""
    if not (args.index or args.beliefs or args.all):
        print("refusing: say what to reset —\n"
              "  --index    drop + recreate the session FTS index (msg, sessions, files)\n"
              "  --beliefs  drop + recreate the belief tables\n"
              "  --all      recreate the whole state.db\n"
              "Curated memory files are never touched.", file=sys.stderr)
        return 1
    conn = db_connect()

    def count(table: str) -> int:
        try:
            return conn.execute(f"SELECT count(*) FROM {table}").fetchone()[0]
        except sqlite3.OperationalError:
            return 0

    if args.all:
        n_msg, n_sess, n_bel = count("msg"), count("sessions"), count("beliefs")
        conn.close()
        for suffix in ("", "-wal", "-shm"):
            (ROOT / f"state.db{suffix}").unlink(missing_ok=True)
        db_connect().close()  # recreate empty immediately
        print(f"state.db recreated — dropped {n_sess} sessions / {n_msg} messages"
              f" / {n_bel} beliefs. Curated memory files untouched.")
        return 0
    if args.index:
        # `files` goes too: it is the incremental-index stamp cache, and left
        # behind it would tell the next index run every transcript is
        # unchanged — a reset that silently never refills.
        n_msg, n_sess, n_files = count("msg"), count("sessions"), count("files")
        for t in ("msg", "sessions", "files"):
            conn.execute(f"DROP TABLE IF EXISTS {t}")
        print(f"index reset — dropped {n_sess} sessions / {n_msg} messages"
              f" / {n_files} file stamps.")
    if args.beliefs:
        n_bel, n_ev = count("beliefs"), count("belief_evidence")
        for t in ("beliefs", "belief_evidence", "belief_fts", "dream_reviewed",
                  "sync_belief_aliases"):
            conn.execute(f"DROP TABLE IF EXISTS {t}")
        print(f"beliefs reset — dropped {n_bel} beliefs / {n_ev} evidence rows.")
    conn.commit()
    conn.close()
    db_connect().close()  # recreate the dropped tables empty
    print("curated memory files untouched.")
    return 0


def main() -> int:
    p = argparse.ArgumentParser(prog="lore", description=__doc__)
    sub = p.add_subparsers(dest="cmd", required=True)

    sp = sub.add_parser("inject", help="SessionStart hook: emit memory snapshot as context")
    sp.add_argument("--cwd")
    sp.add_argument("--scope", choices=SCOPES, help="render only this tier (default: LORE_SCOPE or all)")
    sp.set_defaults(fn=cmd_inject)

    sp = sub.add_parser("snapshot",
                        help="print the memory snapshot as plain text (prepend to a subagent prompt)")
    sp.add_argument("--cwd")
    sp.add_argument("--scope", choices=SCOPES, help="render only this tier (default: LORE_SCOPE or all)")
    sp.set_defaults(fn=cmd_snapshot)

    sp = sub.add_parser(
        "refresh",
        help="UserPromptSubmit hook: re-inject the snapshot on the LORE_REFRESH_SECS throttle",
    )
    sp.add_argument("--cwd")
    sp.set_defaults(fn=cmd_refresh)

    sp = sub.add_parser("memory", help="curated memory: show/add/replace/remove")
    msub = sp.add_subparsers(dest="mcmd", required=True)
    for name in ("show", "add", "replace", "remove"):
        mp = msub.add_parser(name)
        mp.add_argument("--scope", choices=("user", "project", "machine"),
                        required=(name != "show"))
        mp.add_argument("--cwd")
        # ISSUE #41: which BOX a machine-scoped entry is about. Defaults to
        # this host; naming another files a fleet fact about a box lore may
        # never run on. Ignored for user/project scope.
        mp.add_argument("--host", help="machine scope: which host (default: this one)")
        if name in ("replace", "remove"):
            mp.add_argument("--match", required=True)
        if name in ("add", "replace"):
            mp.add_argument("text", nargs="+")
        mp.set_defaults(fn=cmd_memory, mcmd=name)

    mp = msub.add_parser(
        "move", help="retroactive cleanup (issues #40/#41): move an entry into a"
                     " different project's memory, or out of user memory into a"
                     " machine's")
    mp.add_argument("--scope", choices=("user", "project", "machine"), required=True)
    mp.add_argument("--cwd", help="source project (default: cwd)")
    mp.add_argument("--host", help="machine scope: source host (default: this one)")
    mp.add_argument("--match", required=True)
    # Exactly one destination. --to names a project (issue #40); --to-machine
    # names a host (issue #41) and is the migration path for the machine facts
    # already sitting in user memory.
    dst = mp.add_mutually_exclusive_group(required=True)
    dst.add_argument("--to", help="destination project: slug, repo name, or path")
    dst.add_argument("--to-machine", help="destination host (machine scope)")
    mp.set_defaults(fn=cmd_memory, mcmd="move")

    sp = sub.add_parser("project",
                        help="project identity: move everything filed under one slug to another")
    psub = sp.add_subparsers(dest="pcmd", required=True)
    pp = psub.add_parser(
        "move", help="re-file beliefs, evidence, the session index, staged proposals,"
                     " MEMORY.md and the file map from OLD into NEW -- a moved checkout's"
                     " old slug, or a bare belief subject, into the project it is about")
    pp.add_argument("old", help="source: a project slug (or name), or a bare belief subject."
                                " A slug's leading '-' reads as a flag: drop it"
                                " (home-x-doxa) or put -- before the positionals")
    pp.add_argument("new", help="destination: a path that exists, a known slug, or a name")
    pp.add_argument("--dry-run", action="store_true", help="count what would move; write nothing")
    pp.set_defaults(fn=cmd_project, pcmd="move")

    sp = sub.add_parser("filemap",
                        help="project file map (path — purpose): show/add/replace/remove")
    fsub = sp.add_subparsers(dest="fcmd", required=True)
    fp = fsub.add_parser("show")
    fp.add_argument("--cwd")
    fp.set_defaults(fn=cmd_filemap, fcmd="show")
    fp = fsub.add_parser("add")
    fp.add_argument("--cwd")
    fp.add_argument("path", help="repo-relative inside the project; absolute or host:path outside")
    fp.add_argument("purpose", nargs="+")
    fp.set_defaults(fn=cmd_filemap, fcmd="add")
    fp = fsub.add_parser("replace")
    fp.add_argument("--cwd")
    fp.add_argument("--match", required=True)
    fp.add_argument("path")
    fp.add_argument("purpose", nargs="+")
    fp.set_defaults(fn=cmd_filemap, fcmd="replace")
    fp = fsub.add_parser("remove")
    fp.add_argument("--cwd")
    fp.add_argument("--match", required=True)
    fp.set_defaults(fn=cmd_filemap, fcmd="remove")

    sp = sub.add_parser("search", help="FTS5 search over all session transcripts")
    sp.add_argument("query")
    sp.add_argument("--all", action="store_true", help="search all projects from the start")
    sp.add_argument("--limit", type=int, default=5)
    sp.add_argument("--cwd")
    sp.set_defaults(fn=cmd_search)

    sp = sub.add_parser("session", help="read an indexed session")
    sp.add_argument("session_id")
    sp.add_argument("--grep")
    sp.add_argument("--context", type=int, default=2)
    sp.add_argument("--limit", type=int, default=60)
    sp.add_argument("--trunc", type=int, default=500)
    sp.set_defaults(fn=cmd_session)

    sp = sub.add_parser("index", help="(re)index session transcripts")
    sp.add_argument("--force", action="store_true")
    sp.add_argument("--live", nargs="?", const="", metavar="TRANSCRIPT",
                    help="incrementally index one growing transcript (new complete lines"
                         " only); with no value, transcript_path comes from the hook"
                         " payload on stdin")
    sp.set_defaults(fn=cmd_index)

    sp = sub.add_parser("review", help="SessionEnd hook: stage memory/skill proposals")
    sp.add_argument("--transcript")
    sp.add_argument("--cwd")
    sp.add_argument("--latest", action="store_true", help="review newest transcript of this project")
    sp.add_argument("--foreground", action="store_true",
                    help="run the worker inline (for harness-tracked background runs)")
    sp.add_argument("--dry-run", action="store_true", help="print the extraction prompt and exit")
    sp.add_argument("--workers", type=int, default=1,
                    help="parallel deriver calls for --full windows (>1 can "
                         "stage duplicates across windows; triage cost only)")
    sp.add_argument("--full", action="store_true",
                    help="page the WHOLE transcript through the deriver in "
                         "DIGEST_LAST_N-message windows (foreground; use with "
                         "LORE_DEFER_DREAM=1 and run `lore dream` after)")
    sp.set_defaults(fn=cmd_review)

    sp = sub.add_parser("_worker")
    sp.add_argument("jobfile")
    sp.set_defaults(fn=cmd_worker)

    sp = sub.add_parser("backfill", help="review a backlog of past sessions")
    sp.add_argument("--project", action="append",
                    help="project, by slug or any unambiguous substring (repeatable)")
    sp.add_argument("--list", action="store_true", help="list projects and session counts")
    sp.add_argument("--jobs", type=int, default=4, help="projects reviewed in parallel")
    sp.add_argument("--force", action="store_true", help="re-review already-reviewed sessions")
    sp.add_argument("--dry-run", action="store_true", help="show what would run")
    sp.set_defaults(fn=cmd_backfill)

    sp = sub.add_parser("pending", help="list staged proposals")
    sp.add_argument("--cluster", action="store_true",
                    help="group memory proposals by token-overlap theme "
                         "(the sane view after a big backfill); skills stay "
                         "their own lane")
    sp.add_argument("--all", action="store_true",
                    help="list every row even for piles > 50")
    sp.set_defaults(fn=cmd_pending)

    sp = sub.add_parser("approve", help="apply staged proposals")
    sp.add_argument("ids", nargs="+")
    sp.add_argument("--force", action="store_true")
    sp.add_argument("--text",
                    help="one memory proposal only: apply this text instead of "
                         "the staged one (the archive keeps both)")
    sp.add_argument("--match",
                    help="one memory proposal only: replace the existing entry "
                         "this substring names instead of adding; refused, not "
                         "added, when nothing matches")
    sp.set_defaults(fn=cmd_approve)

    sp = sub.add_parser("reject", help="discard staged proposals")
    sp.add_argument("ids", nargs="+")
    sp.set_defaults(fn=cmd_reject)

    sp = sub.add_parser("belief", help="belief store: list/search/show/edges/add/retract")
    bsub = sp.add_subparsers(dest="bcmd", required=True)
    bp = bsub.add_parser("list")
    bp.add_argument("--subject")
    bp.add_argument("--all", action="store_true", help="include superseded/retracted")
    bp.add_argument("--cwd")
    bp.set_defaults(fn=cmd_belief)
    bp = bsub.add_parser("search")
    bp.add_argument("query")
    bp.add_argument("--limit", type=int, default=10)
    bp.add_argument("--include-dormant", action="store_true",
                    help="also match beliefs the dormant sweep parked")
    bp.add_argument("--cwd")
    bp.set_defaults(fn=cmd_belief)
    bp = bsub.add_parser("show")
    bp.add_argument("id", type=int)
    bp.set_defaults(fn=cmd_belief)
    bp = bsub.add_parser("add")
    bp.add_argument("--subject", required=True, help="user | project | free-form peer")
    bp.add_argument("--confidence", type=float, default=0.8)
    bp.add_argument("--evidence")
    bp.add_argument("--cwd")
    bp.add_argument("claim", nargs="+")
    bp.set_defaults(fn=cmd_belief)
    # the binding layer's reader: what this belief rests on and what rests
    # on it. `show` prints the same block under the evidence trail.
    bp = bsub.add_parser("edges",
                         help="relations touching a belief, both directions")
    bp.add_argument("id", type=int)
    bp.set_defaults(fn=cmd_belief)
    bp = bsub.add_parser("retract")
    bp.add_argument("id", type=int)
    bp.add_argument("--reason")
    bp.set_defaults(fn=cmd_belief)
    # ISSUE #51: read-only, like `crosscheck` beside it -- lists same-subject
    # near-duplicate pairs (the population the write-time containment fold
    # now prevents going forward) so a human can retract the redundant one.
    bp = bsub.add_parser("dedup-report",
                         help="read-only report: same-subject near-duplicate beliefs")
    bp.add_argument("--threshold", type=float,
                    help=f"containment floor (default {DUP_CONTAINMENT:.2f},"
                         " the same one that folds at derive time)")
    bp.set_defaults(fn=cmd_dedup_report)

    # the binding layer's traversal views. Read-only except `backfill`.
    sp = sub.add_parser("graph", help="belief graph: stats/neighbours/path/communities")
    gsub = sp.add_subparsers(dest="gcmd", required=True)

    def _common(gp):
        gp.add_argument("--rel", action="append",
                        help="restrict to this relation (repeatable)")
        gp.add_argument("--history", action="store_true",
                        help="include superseded/retracted/dormant beliefs, so"
                             " `supersedes` lineage becomes traversable")
        gp.set_defaults(fn=cmd_graph)

    gp = gsub.add_parser("stats", help="nodes, relations, components, communities, hubs")
    _common(gp)
    gp = gsub.add_parser("neighbours", help="what a belief is bound to, within N hops")
    gp.add_argument("id", type=int)
    gp.add_argument("--depth", type=int, default=2)
    _common(gp)
    gp = gsub.add_parser("path", help="most confident path between two beliefs")
    gp.add_argument("src", type=int)
    gp.add_argument("dst", type=int)
    gp.add_argument("--max-hops", type=int, default=4, dest="max_hops")
    _common(gp)
    gp = gsub.add_parser("communities", help="clusters of mutually related beliefs")
    gp.add_argument("--limit", type=int, default=10)
    _common(gp)
    gp = gsub.add_parser("backfill",
                         help="write the edges the store already implies (supersedes)")
    _common(gp)
    # EXPERIMENTAL: the block LORE_GRAPH_CONTEXT injects on UserPromptSubmit,
    # runnable here against any prompt so the selection and the budget can be
    # inspected without turning the stage on.
    # THE CHEAP PATH TO EDGES: the five verbs are judgements about claims, not
    # about the transcripts they came from, so this reads the store and not one
    # session. Whole active store on a live machine: ~20k tokens, one call.
    gp = gsub.add_parser("derive",
                         help="ask a model for relations between existing beliefs")
    gp.add_argument("--subject", action="append",
                    help="limit to this subject (repeatable); default: user,"
                         " user-model and this project")
    gp.add_argument("--all", action="store_true", help="every subject in the store")
    gp.add_argument("--max-edges", type=int, default=60, dest="max_edges")
    gp.add_argument("--model", help=f"default {DREAMER_MODEL}")
    gp.add_argument("--dry-run", action="store_true", dest="dry_run",
                    help="print the prompt and its token estimate, call nothing")
    gp.add_argument("--cwd")
    gp.set_defaults(fn=cmd_graph)
    gp = gsub.add_parser("context",
                         help="preview the experimental graph-context injection")
    gp.add_argument("--prompt", nargs="*", help="score against this prompt")
    gp.add_argument("--cap", type=int, default=GRAPH_CONTEXT_CAP,
                    help=f"char budget (default {GRAPH_CONTEXT_CAP})")
    gp.add_argument("--hops", type=int, default=GRAPH_CONTEXT_HOPS,
                    help=f"expansion depth (default {GRAPH_CONTEXT_HOPS})")
    gp.add_argument("--cwd")
    gp.set_defaults(fn=cmd_graph)
    gp = gsub.add_parser("html",
                         help="render the graph as mermaid and open it in a browser")
    gp.add_argument("--belief", type=int,
                    help="center on one belief instead of the whole graph")
    gp.add_argument("--depth", type=int, default=2,
                    help="hops from --belief (default 2)")
    gp.add_argument("--max-nodes", type=int, default=HTML_MAX_NODES, dest="max_nodes",
                    help=f"node ceiling for the whole-graph view (default {HTML_MAX_NODES})")
    gp.add_argument("--max-clusters", type=int, default=HTML_MAX_CLUSTERS,
                    dest="max_clusters",
                    help=f"how many disconnected clusters to draw (default"
                         f" {HTML_MAX_CLUSTERS}) — the knob that decides whether the"
                         f" layout is readable or a vertical ribbon")
    gp.add_argument("--out", help="write here instead of LORE_ROOT/graph.html")
    gp.add_argument("--mermaid", action="store_true", help="also print the mermaid source")
    gp.add_argument("--no-open", action="store_true", dest="no_open",
                    help="write the file without launching a browser")
    _common(gp)

    sp = sub.add_parser("ask", help="dialectic evidence pack: beliefs + memory + session hits")
    sp.add_argument("question")
    sp.add_argument("--cwd")
    sp.set_defaults(fn=cmd_ask)

    sp = sub.add_parser("outcome",
                        help="record what happened to a belief (calibration ledger)")
    sp.add_argument("id", type=int)
    sp.add_argument("event", choices=("confirmed", "contradicted", "stale"))
    sp.add_argument("--note", help="short gist of the evidence, e.g. the user's correction")
    sp.set_defaults(fn=cmd_outcome)

    sp = sub.add_parser("audit",
                        help="report path and token matches for a sample of active beliefs")
    sp.add_argument("--sample", type=int, default=10)
    sp.add_argument("--cwd")
    sp.set_defaults(fn=cmd_audit)

    sp = sub.add_parser("consult", help="act-time belief consult: calibrated beliefs STEER, uncalibrated CITE ONLY")
    sp.add_argument("query", nargs="+")
    sp.add_argument("--limit", type=int, default=8)
    sp.set_defaults(fn=cmd_consult)
    sp = sub.add_parser("stats",
                        help="calibration curve: empirical precision per claimed-confidence bucket")
    sp.set_defaults(fn=cmd_stats)

    sp = sub.add_parser("dream", help="reconcile duplicate/contradicting beliefs, stage promotions")
    sp.add_argument("--dry-run", action="store_true")
    sp.add_argument("--cwd")
    sp.set_defaults(fn=cmd_dream)

    # ISSUE #50: read-only. `dream` reconciles WITHIN a subject and writes; this
    # only looks ACROSS the two user subjects and only prints, because which
    # channel owns a claim is a judgement a machine must not make.
    sp = sub.add_parser("crosscheck",
                        help="read-only report: user vs user-model near-duplicate beliefs")
    sp.add_argument("--threshold", type=float,
                    help=f"containment floor (default {DUP_CONTAINMENT:.2f},"
                         " the same one that suppresses at derive time)")
    sp.set_defaults(fn=cmd_crosscheck)

    sp = sub.add_parser("status", help="memory usage, index and pending counts")
    sp.add_argument("--cwd")
    sp.set_defaults(fn=cmd_status)
    sp = sub.add_parser("motd", help="delta view: what changed since you last looked")
    sp.add_argument("--cwd")
    sp.set_defaults(fn=cmd_motd)

    sp = sub.add_parser("statusline", help="one short segment for a custom statusline")
    sp.set_defaults(fn=cmd_statusline)

    sp = sub.add_parser("config",
                        help="effective configuration + stage table; set/unset LORE_* switches")
    sp.add_argument("--json", action="store_true")
    sp.set_defaults(fn=cmd_config, ccmd=None)
    csub = sp.add_subparsers(dest="ccmd")
    cp = csub.add_parser("set", help='write a LORE_* variable into settings.json "env"')
    cp.add_argument("var")
    cp.add_argument("value")
    cp.set_defaults(fn=cmd_config, ccmd="set")
    cp = csub.add_parser("unset", help='remove a LORE_* variable from settings.json "env"')
    cp.add_argument("var")
    cp.set_defaults(fn=cmd_config, ccmd="unset")

    sp = sub.add_parser(
        "provenance",
        help="who wrote each curated entry — approved, in-session, or merely written")
    sp.add_argument("--cwd")
    sp.set_defaults(fn=cmd_provenance)

    sp = sub.add_parser("doctor", help="environment checks")
    sp.add_argument("--cwd")
    sp.set_defaults(fn=cmd_doctor)

    sp = sub.add_parser("sync", help="op log sync: pull then push, status, peers")
    sp.add_argument("--cwd")
    sp.set_defaults(fn=cmd_sync, scmd=None)
    syncsub = sp.add_subparsers(dest="scmd")
    syp = syncsub.add_parser(
        "status", help="machine id/label, unpushed op count, classes on/off, peer cursors")
    syp.add_argument("--cwd")
    syp.set_defaults(fn=cmd_sync_status, scmd="status")
    syp = syncsub.add_parser(
        "resign",
        help="sign this machine's own unsigned ops with the current"
             " LORE_SYNC_HMAC_KEY (dry run by default)")
    syp.add_argument("--apply", action="store_true",
                     help="write the new signatures; default is a dry-run report")
    syp.add_argument("--replace-foreign-key", action="store_true",
                     dest="replace_foreign_key",
                     help="also resign this machine's own ops that are signed"
                          " with a different key (never a foreign machine's ops)")
    syp.add_argument("--cwd")
    syp.set_defaults(fn=cmd_sync_resign, scmd="resign")
    syp = syncsub.add_parser(
        "seed",
        help="back-fill the op log for portable state this store held before"
             " the log existed (dry run by default)")
    syp.add_argument("--apply", action="store_true",
                     help="write the missing ops; default is a dry-run report")
    syp.add_argument("--cwd")
    syp.set_defaults(fn=cmd_sync_seed, scmd="seed")
    syp = syncsub.add_parser(
        "export", help="write a signed, portable op bundle for offline transfer")
    syp.add_argument("path", help="new bundle file (never overwritten)")
    syp.set_defaults(fn=cmd_sync_export, scmd="export")
    syp = syncsub.add_parser(
        "import", help="verify and merge an offline op bundle")
    syp.add_argument("path", help="bundle file produced by sync export")
    syp.set_defaults(fn=cmd_sync_import, scmd="import")
    syp = syncsub.add_parser(
        "push", help="send this machine's unpushed ops to the hub, page by page")
    syp.add_argument("--from", dest="from_seq", type=int, default=None,
                     metavar="SEQ",
                     help="re-send from this local seq instead of the peer cursor"
                          " (--from 0 re-seeds a hub that lost its data)")
    syp.add_argument("--cwd")
    syp.set_defaults(fn=cmd_sync_push, scmd="push")
    syp = syncsub.add_parser(
        "pull",
        help="fetch what the hub and every peer hold, sort into canonical"
             " order, apply")
    syp.add_argument("--peer", metavar="NAME",
                     help="pull from this peer alone — a tailnet node name or"
                          " an http(s) URL, configured or not (Transport B)")
    syp.add_argument("--cwd")
    syp.set_defaults(fn=cmd_sync_pull, scmd="pull")
    syp = syncsub.add_parser(
        "bootstrap",
        help="fill a fresh ROOT from the hub or one peer: pull from 0 and apply")
    syp.add_argument("--merge", action="store_true",
                     help="proceed on a populated ROOT — an ordinary pull,"
                          " with every merge rule applied")
    syp.add_argument("--peer", metavar="NAME",
                     help="start from this peer rather than the hub"
                          " (Transport B has no single place to bootstrap from)")
    syp.add_argument("--cwd")
    syp.set_defaults(fn=cmd_sync_bootstrap, scmd="bootstrap")
    syp = syncsub.add_parser(
        "serve",
        help="Transport B: serve this machine's op log to a peer (pull side"
             " only; loopback unless told otherwise)")
    syp.add_argument("--bind", default="127.0.0.1", metavar="ADDR",
                     help="address to bind (default 127.0.0.1 — put"
                          " `tailscale serve` in front of it)")
    syp.add_argument("--port", type=int, default=None, metavar="N",
                     help="port to bind (default LORE_SYNC_PEER_PORT or"
                          f" {DEFAULT_PEER_PORT})")
    syp.add_argument("--cwd")
    syp.set_defaults(fn=cmd_sync_serve, scmd="serve")
    syp = syncsub.add_parser(
        "login", help='store this machine\'s hub token in settings.json "env"')
    syp.add_argument("token", help="the bearer token, shown once when it was minted")
    syp.set_defaults(fn=cmd_sync_login, scmd="login")
    syp = syncsub.add_parser(
        "classes", help="show or edit LORE_SYNC_CLASSES (+class / -class)")
    syp.add_argument("changes", nargs="*", metavar="+class|-class",
                     help="turn a class on (+) or off (-); no argument shows them")
    syp.set_defaults(fn=cmd_sync_classes, scmd="classes")

    sp = sub.add_parser(
        "teardown",
        help="hand memory back: export curated files to built-in auto-memory, re-enable it",
    )
    sp.add_argument("--dry-run", action="store_true", help="print the plan, write nothing")
    sp.add_argument("--cwd")
    sp.set_defaults(fn=cmd_teardown)

    sp = sub.add_parser("reset", help="drop + recreate derived state (never curated memory)")
    sp.add_argument("--index", action="store_true", help="session FTS index tables")
    sp.add_argument("--beliefs", action="store_true", help="belief tables")
    sp.add_argument("--all", action="store_true", help="the whole state.db")
    sp.set_defaults(fn=cmd_reset)

    # `lore sync classes -beliefs` is the documented spelling (sync.md "The
    # client"), and a leading dash is how argparse recognises an OPTION -- it
    # would reject `-beliefs` as unrecognised before cmd_sync_classes ever
    # ran. Inserting the `--` separator argparse already understands keeps the
    # documented spelling working without teaching every other subcommand a
    # different prefix character.
    argv = sys.argv[1:]
    if argv[:2] == ["sync", "classes"] and "--" not in argv:
        argv = argv[:2] + ["--"] + argv[2:]
    args = p.parse_args(argv)
    return args.fn(args)


if __name__ == "__main__":
    sys.exit(main())
