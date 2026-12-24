# SPDX-License-Identifier: AGPL-3.0-only
"""Belief store: Honcho-pattern queryable claims, distinct from curated core
memory. belief_insert/supersede/subject own the beliefs table; the binding
layer (BELIEF_RELATIONS, edge_insert, edge_support, edge_repoint,
belief_edges) owns belief_edges -- typed relations between beliefs, the one
thing every pairwise measure in this package cannot express, because all of
them measure sameness; the outcomes
ledger (record_outcome, outcome_counts, calibrated_confidence) is the ground
truth the deriver's self-reported confidence gets calibrated against;
dormant_sweep retires beliefs nobody has touched in a while; audit_check /
cmd_audit report path and token matches for a sample of active beliefs;
interaction_model_lines renders the user-model subset for the context
snapshot. `lore belief`, `lore outcome`, `lore audit`, `lore stats`.
"""

import math
import os
import re
import sqlite3
import subprocess
import sys
import uuid
from pathlib import Path

from .config import (
    BELIEF_DORMANT_DAYS,
    INCLUDE_DORMANT,
    agent_id,
    one_line,
    project_slug,
    utcnow,
)
from .gate import current_engine, gate_write, writer_class
from .store import db_connect, fts_expr
from .sync_oplog import append_op, resolve_project_key_for_slug


__all__ = [
    'belief_subject',
    'belief_insert',
    'belief_reinforce',
    'belief_supersede',
    'belief_retract',
    'record_dream_reviewed',
    'BELIEF_RELATIONS',
    'SYMMETRIC_RELATIONS',
    'edge_insert',
    'edge_support',
    'edge_repoint',
    'belief_edges',
    'STRUCTURAL_RELATIONS',
    'PROJECTED_RELATIONS',
    'KNOWN_RELATIONS',
    'ALL_RELATIONS',
    'support_factor',
    'edge_weight',
    'SUPPORT_SCALE',
    'MAX_ASSERTED_SUPPORT',
    'format_edges',
    'format_belief',
    'BELIEF_COLS',
    'BELIEF_COLS_B',
    'cmd_belief',
    'CONTRADICTIONS_TO_DORMANT',
    'record_outcome',
    'outcome_counts',
    'calibrated_confidence',
    'cmd_outcome',
    'AUDIT_PATH',
    'AUDIT_TOKEN',
    'audit_check',
    'cmd_audit',
    'cmd_stats',
    'dormant_sweep',
    'interaction_model_lines',
]

def belief_subject(scope: str, slug: str) -> str:
    # "user-model" stays literal: it is its own belief category (interaction
    # model), counted separately and snapshot-injected -- never folded into
    # the user scope or a project subject.
    if scope == "user-model":
        return "user-model"
    return "user" if scope == "user" else f"project:{slug}"


def _op_project_key(conn: sqlite3.Connection, subject: str) -> "str | None":
    """The wire `project_key` for a belief op, derived from ITS OWN subject
    (sync spec PR 3) -- not from the incidental `project` slug some callers
    also pass for belief_evidence.project's display purposes. `user` and
    `user-model` are global scope (None, same spelling docs/sync-protocol.md
    S3 fixes for "no project"); `project:<slug>` resolves through
    sync_projects the same way every other class's project-scoped op does.
    """
    if subject.startswith("project:"):
        return resolve_project_key_for_slug(conn, subject[len("project:"):])
    return None


def belief_reinforce(
    conn: sqlite3.Connection, bid: int, confidence: float,
    session_id: str | None, project: str | None, note: str | None,
    *, source_engine: "str | None" = None,
) -> None:
    """Attach a new derivation to an EXISTING belief as evidence, instead of a
    new row: lift confidence to the max of old/new and touch `updated`. This is
    what "the same fact, said again" should cost -- one more evidence row on
    the belief that already carries it, not a second belief with its own
    evidence count of one.

    Split out of belief_insert's exact-match branch (ISSUE #51: same-subject
    near-duplicate fold) so both callers that decide "this claim already
    exists" -- an exact restatement here, and a containment match at the
    deriver's write site -- reinforce the same way through one path, rather
    than the fold growing a second copy of this UPDATE+INSERT that could drift.
    """
    row = conn.execute("SELECT confidence, subject, uid FROM beliefs WHERE id = ?", (bid,)).fetchone()
    now = utcnow()
    conn.execute(
        "UPDATE beliefs SET confidence = ?, updated = ? WHERE id = ?",
        (max(row[0], confidence) if row else confidence, now, bid),
    )
    note_text = one_line(note or "")[:300] or None
    engine = current_engine(source_engine)
    conn.execute(
        "INSERT INTO belief_evidence(belief_id, session_id, project, note, created,"
        " source_engine) VALUES(?,?,?,?,?,?)",
        (bid, session_id, project, note_text, now, engine),
    )
    # sync spec PR 3 ("belief" verb `reinforce {uid, confidence, evidence}"):
    # same transaction as the UPDATE+INSERT above -- a crash between them
    # loses both or neither.
    if row:
        project_key = _op_project_key(conn, row[1])
        append_op(conn, "belief", "reinforce", project_key, {
            "uid": row[2], "confidence": max(row[0], confidence),
            "evidence": {"session_id": session_id, "project_key": project_key,
                         "note": note_text, "source_engine": engine},
        })


def belief_insert(
    conn: sqlite3.Connection, subject: str, claim: str, confidence: float,
    session_id: str | None, project: str | None, note: str | None,
    exclude_ids: "set[int] | None" = None, *, via: str = "direct",
    uid: "str | None" = None,
    source_engine: "str | None" = None,
) -> tuple[int, bool]:
    """Insert or reinforce a belief; returns (id, created). An exact restatement
    of an active claim adds evidence and lifts confidence instead of duplicating.
    exclude_ids: never reinforce these ids -- the dreamer's merge passes the two
    source beliefs, because a merged claim identical to a source's text would
    otherwise reuse that source's id and make the caller supersede it by itself,
    dropping the fact entirely (both sources terminal, no survivor).
    via (ISSUE #43): how this belief got in -- "derived" (deriver), "dream"
    (reconciler), "direct" (a trusted CLI write), "approved" (a staged
    proposal the user applied). Stored alongside the detected writer class;
    reinforcement of an existing belief leaves both untouched, since the
    claim's origin is where it FIRST entered the store.
    uid (sync spec PR 3): mint a fresh uuid4 when None (every ordinary
    caller). A caller replaying a remote `insert` op passes the op's own
    uid instead, so the row this machine creates carries the SAME wire
    identity the authoring machine minted -- the property
    test_store_is_a_function_of_its_log rests on."""
    claim = one_line(claim)
    confidence = min(max(confidence, 0.0), 1.0)
    row = conn.execute(
        "SELECT id, confidence FROM beliefs WHERE subject = ? AND lower(claim) = lower(?)"
        " AND status = 'active'",
        (subject, claim),
    ).fetchone()
    if row and exclude_ids and row[0] in exclude_ids:
        row = None
    if row:
        bid, created = row[0], False
        belief_reinforce(conn, bid, confidence, session_id, project, note,
                         source_engine=source_engine)
    else:
        now = utcnow()
        engine = current_engine(source_engine)
        row_uid = uid or str(uuid.uuid4())
        cur = conn.execute(
            "INSERT INTO beliefs(subject, claim, confidence, status, created, updated,"
            " writer, via, uid, source_engine) VALUES(?,?,?,'active',?,?,?,?,?,?)",
            (subject, claim, confidence, now, now, writer_class(), via, row_uid, engine),
        )
        bid, created = cur.lastrowid, True
        conn.execute("INSERT INTO belief_fts(belief_id, claim) VALUES(?,?)", (bid, claim))
        note_text = one_line(note or "")[:300] or None
        conn.execute(
            "INSERT INTO belief_evidence(belief_id, session_id, project, note, created,"
            " source_engine) VALUES(?,?,?,?,?,?)",
            (bid, session_id, project, note_text, now, engine),
        )
        # sync spec PR 3 ("belief" verb `insert {uid, subject, claim,
        # confidence, via, writer, created, evidence{...}}"): same
        # transaction as the three INSERTs above.
        project_key = _op_project_key(conn, subject)
        append_op(conn, "belief", "insert", project_key, {
            "uid": row_uid, "subject": subject, "claim": claim, "confidence": confidence,
            "via": via, "writer": writer_class(), "created": now,
            "source_engine": engine,
            "evidence": {"session_id": session_id, "project_key": project_key,
                         "note": note_text, "source_engine": engine},
        })
    return bid, created


# THE RELATION VOCABULARY. Five verbs, declared -- never derived from a
# relation's name and never open-ended. Each states a dependency the store
# could not express before: containment, the dedup reports and superseded_by
# all measure whether two claims say the SAME thing, so a claim that holds
# only while another holds had nowhere to say so.
#
# Small on purpose. A vocabulary the deriver can hold in mind is one it uses
# consistently; a wide one earns a topical edge between every pair of beliefs
# that mention the same file, which carries nothing the FTS index does not.
BELIEF_RELATIONS = {
    "depends_on": "holds only while the named belief holds",
    "specializes": "is a narrower case of the named belief",
    "explains": "gives the mechanism behind the named belief",
    "contradicts": "cannot be true beside the named belief",
    "applies_when": "applies under the condition the named belief states",
}

# `contradicts` is mutual: A cannot be true beside B exactly when B cannot be
# true beside A. Stored with the lower id first so the two directions are ONE
# row -- two rows asserting one fact is the same double-count the
# distinct-session assertion table exists to prevent. The other four are
# directional and mean something different reversed.
SYMMETRIC_RELATIONS = frozenset({"contradicts", "co_derived"})


def edge_insert(conn: sqlite3.Connection, src: int, dst: int, rel: str, source: str,
                session_id: "str | None" = None, note: "str | None" = None) -> bool:
    """Assert `src -rel-> dst`; returns True when the edge is NEW.

    A repeat assertion adds a row to belief_edge_assertions instead of a
    second edge, and one from a session that already asserted it adds nothing
    at all -- a session restating its own conclusion is one source, not two.
    An unknown `rel`, a self-loop, or a missing endpoint is refused: an edge
    naming a belief that is not there is worse than no edge, because it reads
    as structure.
    """
    if rel not in ALL_RELATIONS or src == dst:
        return False
    if rel in SYMMETRIC_RELATIONS and src > dst:
        src, dst = dst, src
    rows = conn.execute(
        "SELECT id, subject, uid FROM beliefs WHERE id IN (?, ?)", (src, dst)).fetchall()
    if len(rows) != 2:
        return False
    by_id = {r[0]: r for r in rows}
    now = utcnow()
    note_text = one_line(note or "")[:300] or None
    created = conn.execute(
        "INSERT OR IGNORE INTO belief_edges(src, dst, rel, source, session_id, note, created)"
        " VALUES(?,?,?,?,?,?,?)",
        (src, dst, rel, source, session_id, note_text, now),
    ).rowcount == 1
    asserted = False
    if session_id:
        asserted = conn.execute(
            "INSERT OR IGNORE INTO belief_edge_assertions(src, dst, rel, session_id, created)"
            " VALUES(?,?,?,?,?)", (src, dst, rel, session_id, now)).rowcount == 1
    # sync spec PR 3 ("belief" verb `edge {src_uid, dst_uid, rel, source,
    # session_id, note}"): only when THIS call actually changed local
    # state -- a same-session restatement that hits neither INSERT OR
    # IGNORE is a domain no-op and must not grow the log.
    if created or asserted:
        project_key = _op_project_key(conn, by_id[src][1])
        append_op(conn, "belief", "edge", project_key, {
            "src_uid": by_id[src][2], "dst_uid": by_id[dst][2], "rel": rel,
            "source": source, "session_id": session_id, "note": note_text,
        })
    return created


def edge_support(conn: sqlite3.Connection, src: int, dst: int, rel: str) -> int:
    """How many DISTINCT sessions have asserted this edge -- the corroboration
    number, counted the way belief_evidence's distinct sessions are and not the
    way its raw row count is."""
    if rel in SYMMETRIC_RELATIONS and src > dst:
        src, dst = dst, src
    return conn.execute(
        "SELECT count(DISTINCT session_id) FROM belief_edge_assertions"
        " WHERE src = ? AND dst = ? AND rel = ?", (src, dst, rel)).fetchone()[0]


def belief_edges(conn: sqlite3.Connection, bid: int) -> "list[tuple]":
    """Every edge touching `bid` as (direction, other_id, rel, source, support,
    other_claim, other_status), outgoing first. Both directions: a belief's
    neighbourhood is what it rests on AND what rests on it."""
    out = []
    for direction, sql in (
        ("out", "SELECT e.dst, e.rel, e.source, b.claim, b.status FROM belief_edges e"
                " JOIN beliefs b ON b.id = e.dst WHERE e.src = ? ORDER BY e.rel, e.dst"),
        ("in", "SELECT e.src, e.rel, e.source, b.claim, b.status FROM belief_edges e"
               " JOIN beliefs b ON b.id = e.src WHERE e.dst = ? ORDER BY e.rel, e.src"),
    ):
        for other, rel, source, claim, status in conn.execute(sql, (bid,)):
            a, b = (bid, other) if direction == "out" else (other, bid)
            out.append((direction, other, rel, source, edge_support(conn, a, b, rel),
                        claim, status))
    return out


def edge_repoint(conn: sqlite3.Connection, old: int, new: int) -> None:
    """Move every edge off a superseded belief onto its survivor.

    Same reasoning as belief_supersede's re-pointing of belief_evidence: the
    fact survived under a new id, so what the retired id was bound to is what
    the survivor is bound to. An endpoint equal to the survivor is dropped
    rather than moved -- a merge of two bound beliefs would otherwise leave
    the survivor depending on itself. INSERT OR IGNORE, not UPDATE: the
    survivor may already carry the same relation to the same neighbour, and
    that collides with the primary key.
    """
    for col, keep in (("src", "dst"), ("dst", "src")):
        src_expr = "?" if col == "src" else "src"
        dst_expr = "?" if col == "dst" else "dst"
        conn.execute(
            f"INSERT OR IGNORE INTO belief_edges(src, dst, rel, source, session_id, note,"
            f" created) SELECT {src_expr}, {dst_expr}, rel, source, session_id, note, created"
            f" FROM belief_edges WHERE {col} = ? AND {keep} != ?",
            (new, old, new))
        conn.execute(
            f"INSERT OR IGNORE INTO belief_edge_assertions(src, dst, rel, session_id, created)"
            f" SELECT {src_expr}, {dst_expr}, rel, session_id, created"
            f" FROM belief_edge_assertions WHERE {col} = ? AND {keep} != ?",
            (new, old, new))
    conn.execute("DELETE FROM belief_edges WHERE src = ? OR dst = ?", (old, old))
    conn.execute("DELETE FROM belief_edge_assertions WHERE src = ? OR dst = ?", (old, old))


# STRUCTURAL relations: facts about the store itself, not claims a model made.
# Kept OUT of BELIEF_RELATIONS deliberately -- that dict is the deriver's menu
# (relate_conclusion validates against it), and a model must not be able to
# assert that one belief supersedes another. Only this module's own backfill
# writes these.
STRUCTURAL_RELATIONS = {
    "supersedes": "was replaced by the named belief (from beliefs.superseded_by)",
}

# PROJECTED relations exist only in a loaded graph, never in a row. They are
# computed from a table that already holds the same information in a smaller
# shape -- co_derivation from belief_evidence's belief/session incidence -- so
# storing them would be a second copy that can disagree with the first, and a
# large one: projecting every session as a clique is 4,029 edges on a store
# where the capped projection is 277. Named here so the vocabulary is fully
# declared in three tiers and the symmetry invariant is checkable, and kept out
# of ALL_RELATIONS so edge_insert physically cannot write one.
PROJECTED_RELATIONS = {
    "co_derived": "was derived in the same session as the named belief",
}

# The full vocabulary edge_insert admits. The deriver's half is the smaller
# one; the projected tier is deliberately absent.
ALL_RELATIONS = {**BELIEF_RELATIONS, **STRUCTURAL_RELATIONS}

# Every relation name that can appear in a loaded graph, stored or not.
KNOWN_RELATIONS = {**ALL_RELATIONS, **PROJECTED_RELATIONS}

# Distinct-session support turned into a [0,1) weight, with diminishing
# returns and never reaching 1: one session asserting an edge is weak evidence
# for it, a third adds less than the second. SCALE 2.0 puts n=1 at 0.39, n=2
# at 0.63, n=3 at 0.78 -- a single-session relation cannot carry a path on its
# own, which is the honest reading of one model saying so once.
SUPPORT_SCALE = 2.0

# A model-asserted relation never weighs as much as a recorded one, however
# many sessions assert it. Without this the curve reaches exactly 1.0 in
# float64 (1 - exp(-500) rounds to 1), which would make a much-repeated
# inference indistinguishable from `supersedes` -- a transition the store
# observed. The gap is the same one cmd_consult keeps between a calibrated
# belief and an asserted one, held open here in the arithmetic.
MAX_ASSERTED_SUPPORT = 0.99


def support_factor(n: int) -> float:
    """1 - exp(-n / SUPPORT_SCALE) over a DISTINCT-SESSION count, capped below
    certainty at MAX_ASSERTED_SUPPORT."""
    return min(1.0 - math.exp(-n / SUPPORT_SCALE), MAX_ASSERTED_SUPPORT)


def edge_weight(conn: sqlite3.Connection, src: int, dst: int, rel: str,
                source: str) -> float:
    """The per-hop weight a path multiplies through.

    A structural edge is 1.0: `supersedes` is a transition the store recorded,
    not a claim anyone made, so there is nothing to discount. Everything else
    is model-asserted and weighs its distinct-session support -- the same
    reason cmd_consult admits only outcome-calibrated beliefs to STEER, applied
    to relations instead of claims.
    """
    if source == "structural" or rel in STRUCTURAL_RELATIONS:
        return 1.0
    return support_factor(edge_support(conn, src, dst, rel))


def belief_supersede(conn: sqlite3.Connection, bid: int, by: int | None, reason: str) -> None:
    # never let a belief supersede itself, and only transition an ACTIVE one:
    # a late/second dreamer racing the same DB (dream_run holds a lock now, but
    # belt-and-braces) must not overwrite an already-terminal belief's
    # superseded_by/resolution.
    if by == bid:
        return
    row = conn.execute("SELECT subject, uid FROM beliefs WHERE id = ?", (bid,)).fetchone()
    n = conn.execute(
        "UPDATE beliefs SET status = 'superseded', superseded_by = ?, resolution = ?,"
        " updated = ? WHERE id = ? AND status = 'active'",
        (by, one_line(reason)[:300], utcnow(), bid),
    ).rowcount
    if by and n:
        conn.execute("UPDATE belief_evidence SET belief_id = ? WHERE belief_id = ?", (by, bid))
        edge_repoint(conn, bid, by)
        # sync spec PR 3 ("belief" verb `supersede {uid, by_uid, reason}"):
        # `by is None` is belief_retract's own transitional step (below) --
        # it never appends here, only belief_retract's OWN `retract` op does.
        if row:
            by_row = conn.execute("SELECT uid FROM beliefs WHERE id = ?", (by,)).fetchone()
            project_key = _op_project_key(conn, row[0])
            append_op(conn, "belief", "supersede", project_key, {
                "uid": row[1], "by_uid": by_row[0] if by_row else None,
                "reason": one_line(reason)[:300],
            })


def belief_retract(conn: sqlite3.Connection, bid: int, reason: str) -> bool:
    """Retract a belief unconditionally -- the CLI `lore belief retract` and
    approved-pending-retraction path (previously duplicated inline in
    cmd_belief and pending.apply_item; consolidated here so the `retract` op
    below is appended from exactly one place).

    Two local writes, same as before this consolidation: belief_supersede
    (transitions active -> superseded, by=None, so IT appends no op -- see
    its own docstring) followed by an unconditional status='retracted',
    matching the ORIGINAL two-step inline behaviour byte for byte. Returns
    False when the belief does not exist.
    """
    row = conn.execute("SELECT subject, uid FROM beliefs WHERE id = ?", (bid,)).fetchone()
    if not row:
        return False
    belief_supersede(conn, bid, None, reason)
    n = conn.execute("UPDATE beliefs SET status = 'retracted' WHERE id = ?", (bid,)).rowcount
    if n:
        project_key = _op_project_key(conn, row[0])
        append_op(conn, "belief", "retract", project_key, {"uid": row[1]})
    return bool(n)


def record_dream_reviewed(conn: sqlite3.Connection, a: int, b: int) -> bool:
    """Record that the dreamer considered the pair (a, b) and decided
    "keep both" -- dream_run's own INSERT OR IGNORE INTO dream_reviewed,
    pulled out here so the `dream_reviewed` op (sync spec PR 3) has one
    call site. Returns whether the pair was newly recorded."""
    rows = conn.execute("SELECT id, uid FROM beliefs WHERE id IN (?, ?)", (a, b)).fetchall()
    by_id = {r[0]: r[1] for r in rows}
    lo, hi = min(a, b), max(a, b)
    created = conn.execute(
        "INSERT OR IGNORE INTO dream_reviewed VALUES(?,?)", (lo, hi)).rowcount == 1
    if created and a in by_id and b in by_id:
        subject = conn.execute("SELECT subject FROM beliefs WHERE id = ?", (a,)).fetchone()
        project_key = _op_project_key(conn, subject[0]) if subject else None
        append_op(conn, "belief", "dream_reviewed", project_key,
                 {"a_uid": by_id[a], "b_uid": by_id[b]})
    return created


def format_belief(conn: sqlite3.Connection, row, with_evidence: bool = False) -> str:
    bid, subject, claim, conf, status = row[:5]
    n_ev, n_sess = conn.execute(
        "SELECT count(*), count(DISTINCT session_id) FROM belief_evidence"
        " WHERE belief_id = ?", (bid,)
    ).fetchone()
    # ISSUE #43: show provenance when the row has it. Beliefs written before
    # 0.36.0 have NULL via/writer and render exactly as they always did --
    # no retroactive label for something the store never recorded.
    prov = conn.execute("SELECT via, writer, source_engine FROM beliefs WHERE id = ?",
                        (bid,)).fetchone()
    via = (prov[0] if prov else None) or ""
    tag = f", via {via}" if via else ""
    engine = (prov[2] if prov else None) or ""
    if engine and engine != "unknown":
        tag += f", engine {engine}"
    # BOTH counts, because they answer different questions and only one of them
    # is corroboration: a live store held a belief with 12 evidence rows from 6
    # sessions, and the row count alone reads as twice the independent support
    # it has. Shown only when they differ, so the common case is unchanged.
    ev = f"{n_ev} evidence"
    if n_sess and n_sess != n_ev:
        ev += f" / {n_sess} session" + ("s" if n_sess != 1 else "")
    out = f"[{bid}] ({subject}, conf {conf:.2f}, {status}, {ev}{tag}) {claim}"
    if with_evidence:
        for sid, proj, note, created, source_engine in conn.execute(
            "SELECT session_id, project, note, created, source_engine FROM belief_evidence"
            " WHERE belief_id = ? ORDER BY created", (bid,)
        ):
            source = f" [{source_engine}]" if source_engine and source_engine != "unknown" else ""
            out += f"\n    {created or '?'} session {sid or '?'}{source}" + (f": {note}" if note else "")
    return out


def format_edges(conn: sqlite3.Connection, bid: int) -> str:
    """The edge block for one belief, or "" when it has none. `support` is the
    distinct-session count; `source` says who asserted it, and "derived" means
    a model did -- as uncalibrated as a deriver-claimed confidence, and to be
    weighed the same way."""
    rows = belief_edges(conn, bid)
    if not rows:
        return ""
    out = ["  relations:"]
    for direction, other, rel, source, support, claim, status in rows:
        arrow = f"--{rel}-->" if direction == "out" else f"<--{rel}--"
        # a structural edge came from the store's own state, not from a session
        # asserting it, so it has no session count and needs none -- "n=0" would
        # read as "nobody has corroborated this" about an edge that is certain.
        basis = "observed" if source == "structural" else f"n={support}"
        tag = f"{source}, {basis}" + (f", {status}" if status != "active" else "")
        out.append(f"    {arrow} [{other}] ({tag}) {one_line(claim)[:120]}")
    return "\n".join(out)


BELIEF_COLS = "id, subject, claim, confidence, status"
BELIEF_COLS_B = "b.id, b.subject, b.claim, b.confidence, b.status"


def cmd_belief(args) -> int:
    conn = db_connect()
    slug = project_slug(getattr(args, "cwd", None) or os.getcwd())
    if args.bcmd == "add":
        subject = belief_subject(args.subject, slug) if args.subject in ("user", "project") else args.subject
        # ISSUE #43 write gate: beliefs feed /lore:ask, consult and the
        # interaction-model section of the snapshot, so a CLI belief write
        # from a hook/detached context stages for approval. The DERIVER's own
        # writes go through belief_insert directly and are untouched by this
        # -- they are the outcome-calibrated half of the premise, not the
        # unapproved half.
        staged = gate_write({"kind": "belief", "action": "add", "subject": args.subject,
                             "claim": " ".join(args.claim), "confidence": args.confidence,
                             "evidence": args.evidence or "", "project": slug})
        if staged is not None:
            return staged
        bid, created = belief_insert(
            conn, subject, " ".join(args.claim), args.confidence, None, slug,
            args.evidence, via="direct",
        )
        conn.commit()
        print(f"belief {bid} {'created' if created else 'reinforced'}.")
        return 0
    if args.bcmd == "retract":
        staged = gate_write({"kind": "belief", "action": "retract", "id": args.id,
                             "reason": args.reason or "", "project": slug})
        if staged is not None:
            return staged
        belief_retract(conn, args.id, args.reason or "manually retracted")
        conn.commit()
        print(f"belief {args.id} retracted.")
        return 0
    if args.bcmd == "show":
        row = conn.execute(f"SELECT {BELIEF_COLS} FROM beliefs WHERE id = ?", (args.id,)).fetchone()
        if not row:
            print("no such belief.", file=sys.stderr)
            return 1
        print(format_belief(conn, row, with_evidence=True))
        edges = format_edges(conn, args.id)
        if edges:
            print(edges)
        return 0
    if args.bcmd == "edges":
        row = conn.execute(f"SELECT {BELIEF_COLS} FROM beliefs WHERE id = ?",
                           (args.id,)).fetchone()
        if not row:
            print("no such belief.", file=sys.stderr)
            return 1
        print(format_belief(conn, row))
        edges = format_edges(conn, args.id)
        print(edges if edges else "  (no relations recorded)")
        return 0
    if args.bcmd == "search":
        rows = []
        statuses = ("('active','dormant')"
                    if getattr(args, "include_dormant", False) or INCLUDE_DORMANT
                    else "('active')")
        for expr in (fts_expr(args.query), fts_expr(args.query, " OR ")):
            if not expr:
                print("empty query", file=sys.stderr)
                return 1
            rows = conn.execute(
                f"SELECT {BELIEF_COLS_B} FROM beliefs b JOIN belief_fts f ON b.id = f.belief_id"
                f" WHERE belief_fts MATCH ? AND b.status IN {statuses}"
                " ORDER BY bm25(belief_fts) LIMIT ?",
                (expr, args.limit),
            ).fetchall()
            if rows:
                break
        for row in rows:
            print(format_belief(conn, row))
        if not rows:
            print("no matching beliefs.")
        return 0
    # list
    sql = f"SELECT {BELIEF_COLS} FROM beliefs WHERE 1=1"
    params: list = []
    if not args.all:
        sql += " AND status = 'active'"
    if args.subject:
        subject = belief_subject(args.subject, slug) if args.subject in ("user", "project") else args.subject
        sql += " AND subject = ?"
        params.append(subject)
    sql += " ORDER BY subject, confidence DESC"
    rows = conn.execute(sql, params).fetchall()
    for row in rows:
        print(format_belief(conn, row))
    print(f"({len(rows)} beliefs)")
    return 0


CONTRADICTIONS_TO_DORMANT = 2


def record_outcome(conn: sqlite3.Connection, belief_id: int, event: str, source: str,
                   session_id: "str | None" = None, agent: "str | None" = None,
                   note: "str | None" = None, *, uid: "str | None" = None) -> None:
    """One ledger row; the single write path for every source (dream/user/audit),
    so the dormancy trigger below cannot be bypassed by one of them.

    uid (sync spec PR 4): mint a fresh uuid4 when None (every ordinary
    caller). A caller replaying a remote `outcome` op passes the op's own uid,
    so the ledger row this machine writes carries the SAME wire identity the
    authoring machine minted -- the same rule belief_insert's `uid` parameter
    already applies to a replayed `insert`, and for the same reason: a row
    whose uid differs per machine is a row the log cannot reproduce."""
    outcome_uid = uid or str(uuid.uuid4())
    note_text = one_line(note or "")[:300] or None
    agent_val = agent or agent_id()
    conn.execute(
        "INSERT INTO belief_outcomes(belief_id, event, source, session_id, agent, note,"
        " created, uid) VALUES(?,?,?,?,?,?,?,?)",
        (belief_id, event, source, session_id, agent_val, note_text, utcnow(), outcome_uid),
    )
    row = conn.execute("SELECT subject, uid FROM beliefs WHERE id = ?", (belief_id,)).fetchone()
    project_key = _op_project_key(conn, row[0]) if row else None
    # sync spec PR 3 ("belief" verb `outcome {uid, belief_uid, event, source,
    # session_id, agent, note}"): append-only ledger row, so every call is a
    # genuinely new mutation -- no idempotence check needed, unlike insert.
    if row:
        append_op(conn, "belief", "outcome", project_key, {
            "uid": outcome_uid, "belief_uid": row[1], "event": event, "source": source,
            "session_id": session_id, "agent": agent_val, "note": note_text,
        })
    if event == "contradicted" and source != "audit":
        n = conn.execute(
            "SELECT count(*) FROM belief_calibration_outcomes"
            " WHERE belief_id = ? AND event = 'contradicted'",
            (belief_id,),
        ).fetchone()[0]
        if n >= CONTRADICTIONS_TO_DORMANT:
            # status guard: a superseded/retracted belief keeps its terminal
            # status — only an active one is pulled from the working set.
            cur = conn.execute(
                "UPDATE beliefs SET status = 'dormant', updated = ?"
                " WHERE id = ? AND status = 'active'",
                (utcnow(), belief_id),
            )
            # sync spec PR 3 ("belief" verb `status {uid, active|dormant}"):
            # append only when the UPDATE actually transitioned this row.
            if cur.rowcount and row:
                append_op(conn, "belief", "status", project_key,
                         {"uid": row[1], "status": "dormant"})


def outcome_counts(conn: sqlite3.Connection, belief_id: int) -> tuple[int, int, int]:
    """(confirms, contradicts, stales) eligible for calibration."""
    row = conn.execute(
        "SELECT coalesce(sum(event = 'confirmed'), 0),"
        " coalesce(sum(event = 'contradicted'), 0), coalesce(sum(event = 'stale'), 0)"
        " FROM belief_calibration_outcomes WHERE belief_id = ?",
        (belief_id,),
    ).fetchone()
    return int(row[0]), int(row[1]), int(row[2])


def calibrated_confidence(prior: float, confirms: int, contradicts: int) -> float:
    """Beta posterior mean over the deriver's claimed confidence.

    The prior counts as 2 pseudo-observations split by the claimed number
    (alpha = prior*2 + confirms, beta = (1-prior)*2 + contradicts): with no
    outcomes the value IS the prior, and each real outcome outweighs the
    self-report a little more. Prior strength 2 is deliberately weak — three
    contradictions drag a 0.9 claim under 0.4.
    """
    alpha = prior * 2 + confirms
    beta = (1 - prior) * 2 + contradicts
    return alpha / (alpha + beta)


def cmd_outcome(args) -> int:
    """Manual/pushback path: the user (or the agent relaying the user's
    correction) records what actually happened to a cited belief."""
    conn = db_connect()
    row = conn.execute(
        "SELECT id, claim, status FROM beliefs WHERE id = ?", (args.id,)
    ).fetchone()
    if not row:
        print("no such belief.", file=sys.stderr)
        return 1
    record_outcome(conn, args.id, args.event, "user", note=args.note)
    conn.commit()
    c, x, s = outcome_counts(conn, args.id)
    status = conn.execute("SELECT status FROM beliefs WHERE id = ?", (args.id,)).fetchone()[0]
    print(f"belief {args.id}: {args.event} recorded "
          f"({c} confirmed / {x} contradicted / {s} stale, status {status}).")
    if status != row[2]:
        print(f"belief {args.id} went {status}: "
              f"{CONTRADICTIONS_TO_DORMANT} contradictions retire a claim from the working set.")
    return 0


AUDIT_PATH = re.compile(r"/[\w./~-]+/[\w./-]+")
AUDIT_TOKEN = re.compile(r"\b[A-Za-z_]\w*=[^\s'\"]+|--[a-z][\w-]+")


def audit_check(claim: str, cwd: str) -> tuple[str, str]:
    """(verdict, detail): MATCH / NO_MATCH / UNCHECKABLE for a claim fragment.

    Check the path first when both appear. Strip trailing sentence punctuation
    from a matched path
    ("lives at /opt/x/y." would otherwise never exist). A token grep outside a
    git repo or with Git missing is UNCHECKABLE.
    """
    m = AUDIT_PATH.search(claim)
    if m:
        p = Path(os.path.expanduser(m.group(0).rstrip(".,;:")))
        return ("MATCH" if p.exists() else "NO_MATCH", f"path {p}")
    m = AUDIT_TOKEN.search(claim)
    if m:
        token = m.group(0).rstrip(".,;:")
        try:
            # -e + trailing "--": the interesting tokens are exactly the ones
            # that LOOK like git options (--flag-name), so the pattern must be
            # marked as a pattern or git grep eats it as its own flag.
            # The repository's own configuration must not start a program.
            r = subprocess.run(["git", "-c", "core.fsmonitor=false", "grep", "--no-textconv",
                                "--no-recurse-submodules", "-q", "-F", "-e", token, "--"], cwd=cwd,
                               env={**os.environ, "GIT_NO_LAZY_FETCH": "1"},
                               capture_output=True, timeout=10)
        except (OSError, subprocess.TimeoutExpired):
            return ("UNCHECKABLE", f"git grep unavailable for {token!r}")
        if r.returncode == 0:
            return ("MATCH", f"git grep {token!r} in {cwd}")
        if r.returncode == 1:
            return ("NO_MATCH", f"git grep {token!r} in {cwd}: no match")
        return ("UNCHECKABLE", f"{cwd} is not a git repo")
    return ("UNCHECKABLE", "no machine-checkable fragment")


def cmd_audit(args) -> int:
    """Sample active beliefs and report heuristic matches for human review."""
    conn = db_connect()
    cwd = getattr(args, "cwd", None) or os.getcwd()
    rows = conn.execute(
        f"SELECT {BELIEF_COLS} FROM beliefs WHERE status = 'active'"
        " ORDER BY RANDOM() LIMIT ?",
        (args.sample,),
    ).fetchall()
    legacy = conn.execute(
        "SELECT count(*) FROM belief_outcomes WHERE source = 'audit'"
    ).fetchone()[0]
    conn.close()
    if not rows:
        print("no active beliefs to audit.")
    for bid, subject, claim, conf, _status in rows:
        verdict, detail = audit_check(claim, cwd)
        print(f"[{bid}] ({subject}, conf {conf:.2f}) {claim}")
        print(f"      {verdict} — {detail}")
    print(f"\naudited {len(rows)} belief(s). Legacy audit outcomes: {legacy}.")
    return 0


def cmd_stats(args) -> int:
    """Calibration display: does a deriver-claimed 0.9 outperform a 0.6?

    Buckets over ALL beliefs, not only active — a belief contradicted into
    dormancy is precisely the evidence the curve exists to show, and dropping
    it would bias every bucket upward. Empirical precision counts stale in
    the denominator: a stale claim answered questions wrongly, whichever
    event name retired it.
    """
    conn = db_connect()
    total, legacy = conn.execute(
        "SELECT count(*), count(CASE WHEN source = 'audit' THEN 1 END) FROM belief_outcomes"
    ).fetchone()
    eligible = total - legacy
    rows = conn.execute(
        "SELECT round(b.confidence, 1) AS bucket, count(DISTINCT b.id), count(o.id),"
        " coalesce(sum(o.event = 'confirmed'), 0),"
        " coalesce(sum(o.event = 'contradicted'), 0), coalesce(sum(o.event = 'stale'), 0)"
        " FROM beliefs b LEFT JOIN belief_calibration_outcomes o ON o.belief_id = b.id"
        " GROUP BY bucket ORDER BY bucket"
    ).fetchall()
    print("claimed  n_beliefs  n_outcomes  precision")
    for bucket, nb, no, c, x, s in rows:
        prec = f"{c / (c + x + s):.2f}" if (c + x + s) else "    -"
        print(f"{bucket:>7.1f}  {nb:>9}  {no:>10}  {prec:>9}")
    print(f"\nledger total: {total} outcome row(s)")
    print(f"calibration outcomes: {eligible}. Legacy audit outcomes excluded: {legacy}.")
    if eligible < 100:
        # loud on purpose: below ~100 outcomes the per-bucket precision is a
        # handful of coin flips, and a confident-looking table would invite
        # exactly the overtrust this ledger exists to end.
        print(f"!!! UNCALIBRATED — n={eligible}, display gate at 100 !!!")
        print("!!! per-bucket precision below is anecdote, not a curve — keep"
              " recording verified outcomes (lore outcome) !!!")
    return 0


def dormant_sweep(conn: sqlite3.Connection, days: int = BELIEF_DORMANT_DAYS) -> int:
    """Move stale active beliefs to 'dormant'; returns how many moved.

    Runs inside dream_run, before reconciliation, so a belief going dormant
    leaves the candidate set and the prompt in the same pass. confidence >=
    0.95 is exempt: near-certainty was earned through reinforcement and should
    not age out just because nobody asked. Timestamps are the ISO-Z strings
    utcnow() writes; sqlite's datetime('now', '-N day') renders with a space
    where ours has a 'T', which only matters when the date parts are equal —
    a boundary-day belief goes dormant one sweep late, never early.

    sync spec PR 3: one `status` op per row swept (ISSUE the bulk single-
    statement UPDATE used to be -- individual rows are now needed to name
    which uid transitioned), so this SELECTs the candidate set first and
    updates row by row instead of in one statement. Same rows end up
    dormant either way; only the number of round trips changed.
    """
    rows = conn.execute(
        "SELECT id, subject, uid FROM beliefs WHERE status = 'active' AND confidence < 0.95"
        " AND coalesce(last_referenced, updated) < datetime('now', ?)",
        (f"-{days} day",),
    ).fetchall()
    if not rows:
        return 0
    now = utcnow()
    conn.executemany(
        "UPDATE beliefs SET status = 'dormant', updated = ? WHERE id = ?",
        [(now, r[0]) for r in rows],
    )
    for bid, subject, uid in rows:
        project_key = _op_project_key(conn, subject)
        append_op(conn, "belief", "status", project_key, {"uid": uid, "status": "dormant"})
    return len(rows)


def interaction_model_lines(limit: int = 5) -> "list[str]":
    """Top active user-model beliefs for the snapshot's Interaction model
    section (2026-08-22). Transparency IS the safeguard here: the user sees
    the derived model of them that is active, labeled uncalibrated, every
    session -- response-shaping earns visibility, not a gate; actions still
    require curated memory or calibrated beliefs."""
    try:
        conn = db_connect()
        rows = conn.execute(
            "SELECT b.id, claim, confidence, source_engine,"
            " (SELECT count(*) FROM belief_calibration_outcomes o WHERE o.belief_id = b.id)"
            " FROM beliefs b WHERE status = 'active' AND subject = 'user-model'"
            " ORDER BY confidence DESC, updated DESC LIMIT ?", (limit,)).fetchall()
        if rows:
            conn.execute(
                "UPDATE beliefs SET last_referenced = ? WHERE id IN (%s)"
                % ",".join(str(r[0]) for r in rows), (utcnow(),))
            conn.commit()
        rows = [r[1:] for r in rows]
    except Exception:                                   # noqa: BLE001
        return []
    return [f"- {one_line(c)[:160]} (conf {v:.2f}{', n=' + str(n) if n else ''}"
            f"{', source ' + engine if engine and engine != 'unknown' else ''})"
            for c, v, engine, n in rows]
