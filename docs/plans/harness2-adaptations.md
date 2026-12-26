# Harness² Adaptations for LORE

Status: **Proposed** — design and implementation plan; none of the extensions below exist in `lore-core` yet.

This plan translates four mechanisms from [google-research/harness2](https://github.com/google-research/harness2) into LORE's existing skill-evaluation, background-review, and memory-curation pipelines. The goal is to tighten causal attribution in skill experiments, keep capped always-on memory lean, and block evaluation leakage without relaxing LORE's human write gate.

## Motivation and Scope

LORE already isolates recall from write authority through staged proposals (`pending.rs`), offline regression suites ([skill-evaluation.md](../skill-evaluation.md)), and hard-capped curated memory (`user`, `project`, `machine`). Two gaps remain where Harness² offers concrete patterns: LORE's skill evaluator cannot separate helpful single changes from multi-edit noise (`confounded` attribution), and LORE's background reviewer (`review_prompt.rs`) competes for a tight 9,000-character `user` memory cap without enforcing component-tier tradeoffs.

Out of scope for LORE are autonomous edits to host system prompts, live test-time harness search loops, and ground-truth-free delivery selection. Runtime agent orchestration and container/tool-loop enforcement belong in DOXA rather than `lore-core`.

```mermaid
flowchart LR
    T["Session Digest & Tool Calls"] --> R["Detached Reviewer (review.rs)"]
    R -->|"INV / DOM Skill Proposal"| G["Static Anti-Leak Guard"]
    G --> E["lore skills evaluate (skill_evaluation.rs)"]
    E -->|"Baseline vs Candidate Traces"| A["Edit-Contrast Attribution (helped / hurt / confounded)"]
    A -->|"Advisory Evidence Only"| H["Human Review (lore pending / approve)"]
```

The flow above extends LORE's existing skill pipeline rather than replacing any gate. Every automated step produces advisory hashes and contrast rows that attach to a pending proposal, while human review remains the only authority that installs a `SKILL.md` revision.

## Workstream 1: Contrastive Edit Attribution (`skill_evaluation.rs`)

Currently, `evaluate()` in `rust/lore-core/src/skill_evaluation.rs` runs `baseline` and `candidate` arms across `train`, `replay`, `validation`, and one-shot `test` splits via `run_case()`, then attaches pass/fail counts to `lore.skill-evaluation.v1` reports. As documented in [skill-evaluation.md](../skill-evaluation.md), those integer gates do not tell a human reviewer which specific edit inside a revised `SKILL.md` caused a behavioral delta or whether multiple simultaneous changes confounded the result.

To address this, `skill_evaluation.rs` should generate a structured edit-contrast block alongside each `lore.skill-evaluation.v1` report before `summary()` exposes it to `lore pending show`. For each modified section or rule between `baseline` and `candidate`, the evaluator records an explicit verdict following Harness²'s attribution contract:

| Planned field | Allowed values | Meaning in `lore.skill-evaluation.v1` |
|---|---|---|
| `component_diff` | unified diff hunk id + section heading | Exact rule or step changed between `baseline` and `candidate` |
| `contrast_cases` | list of `{case, baseline_passed, candidate_passed}` | Execution flips observed in `run_case()` traces |
| `verdict` | `helped`, `hurt`, `no_observed_effect`, `confounded` | Causal classification anchored to trace diffs |
| `lesson_eligible` | boolean | False whenever `verdict` is `confounded` or only one split flips |

When more than one independent rule changes in a single candidate `SKILL.md` without intermediate ablation, the attribution pass defaults to `confounded` instead of claiming a causal link. A `confounded` verdict stays visible as a warning in `lore pending show`, prompting the operator either to split the revision or to approve it conservatively.

#### ✅ Do · ❌ Don't
- ✅ Default multi-hunk or single-case wins to `confounded` and cite exact `trace_sha256` pairs.
- ❌ Never infer causal credit from a candidate passing overall when multiple rules changed together.

## Workstream 2: Orthogonal `INV` and `DOM` Skill Revisions (`review.rs`, `skills.rs`)

When `skills::update_admitted()` triggers an `update` proposal after repeated skill failures in `skill_usage.json`, `review_prompt.rs` (`_REVIEW_SKILLS_RECIPE`) currently asks the reviewer for one blended `SKILL.md` rewrite. In practice, failures mix two distinct layers: mechanical command/verification ordering (`INV`) and domain rules or edge-case contracts (`DOM`).

Introducing an optional `axis` tag (`inv` or `dom`) on staged skill update proposals allows LORE's review and skill-evaluation pipeline to keep procedural fixes cleanly separated from domain rules. Under this design, a retry-loop or missing-verification failure produces a focused `inv` candidate (for example, adding a post-write read-back check or fixed flags), while a domain contract failure produces a `dom` candidate without rewriting working shell steps.

- **Procedural (`inv`) candidate:** Targets step ordering, exact CLI flags, error fallbacks, and deterministic post-checks in `SKILL.md`.
- **Domain (`dom`) candidate:** Targets preconditions, output contracts, scope constraints, and domain edge cases.

> **Note:** Both candidates still enter `pending` as separate exact-byte proposals (`lore.skill-candidate.v1`) and require independent evaluation and human approval. LORE never auto-merges or composes candidates behind the operator's back.

#### ✅ Do · ❌ Don't
- ✅ Keep `inv` and `dom` revisions as separate proposals when a trace shows both command errors and domain omissions.
- ❌ Never silently compose two unreviewed skill patches into one pending item.

## Workstream 3: Component-Tier Budget & Trigger Hygiene (`review_prompt.rs`, `standalone_ops.rs`)

Curated `user` memory is hard-capped (9,000 characters by default; configurable via `LORE_MEMORY_CAP`) and injected into every session, whereas `skills/` entries load on demand only when matched or invoked. Without explicit component-tier guidance in `review_prompt.rs`, the reviewer stages detailed multi-step workflows or host facts into `user` memory, saturating the cap and forcing eviction pressure.

Updating `_REVIEW_MEMORY_RULES` and `_REVIEW_SKILLS_SIGNAL` in `rust/lore-core/src/review_prompt.rs` formalizes Harness²'s cost hierarchy across LORE's storage tiers. New entries that require conditional multi-step execution (`>= 3` steps) or deterministic validation belong in `skills/<name>/SKILL.md` with an explicit one-line `cue` trigger, while every always-on `memory` addition past 80% capacity must pair with a `replace` consolidation rather than appending.

In addition, `lore doctor` (implemented in `standalone_ops.rs`) should surface two non-mutating diagnostics so operators catch dead weight early:
- **Orphan learned skills:** Flag installed learned skills in `cfg.skills` that lack a concise `cue`/trigger description or show zero `candidates()` hits over recent sessions.
- **Saturated always-on memory:** Report `user`/`project` memory entries exceeding 80% cap alongside candidate multi-line entries eligible for consolidation or skill extraction.

#### ✅ Do · ❌ Don't
- ✅ Pair `memory` additions with `replace` merges once `user` or `project` usage exceeds 80%.
- ❌ Never dump a multi-step runbook into always-on `user` or `project` memory when an on-demand skill fits.

## Workstream 4: Static Anti-Leak & Meta-Word Guards (`skill_evaluation.rs`)

The existing `quality()` function in `rust/lore-core/src/skill_evaluation.rs` already checks candidate byte caps (`16 KiB`), growth bounds (`2x` and `4096` bytes over baseline), and exact normalized `answer_markers`. As [skill-evaluation.md](../skill-evaluation.md) notes, those checks miss paraphrased leaks, benchmark-meta gaming phrases (such as "the grader expects"), and raw test fixture identifiers copied into a candidate skill.

Extending `quality()` with a deterministic pre-execution scan closes that gap before any `run_case()` execution spends runner budget. Candidate `SKILL.md` text and attached experience notes are scanned for forbidden evaluation terms (`benchmark`, `grader`, `rubric`, `evaluation score`) and for non-normalized case/fixture identifiers extracted from the frozen `Suite` manifest (`Suite.cases[*].id` and fixture filenames). Failing candidates are still stored under `skill-evaluations/candidates` with `status: "quality_failed"` for auditability, matching LORE's existing retention model.

## Rollout Phases and Verification

Each phase lands as a focused PR against protected `main` (`test (3.12)` and `macos-native` CI gates green) with negative-control unit tests matching LORE's existing test style.

| Phase | Target modules | Minimum verification gate |
|---|---|---|
| 1. Contrastive attribution | `rust/lore-core/src/skill_evaluation.rs` | Unit tests proving multi-hunk edits yield `confounded` and single-hunk flips cite exact `trace_sha256` pairs |
| 2. `INV` / `DOM` update split | `rust/lore-core/src/review_prompt.rs`, `review.rs`, `skills.rs` | Golden prompt & `stage_proposals()` tests verifying `axis` tagging without changing default write gates |
| 3. Tier budget & `doctor` hints | `rust/lore-core/src/review_prompt.rs`, `standalone_ops.rs` | Doctor output tests on saturated memory and unreferenced skills; existing `test_write_gate.py` green |
| 4. Anti-leak guard | `rust/lore-core/src/skill_evaluation.rs` | Negative-control tests rejecting rubric terms and fixture IDs inside `quality()` while preserving candidate artifacts |
