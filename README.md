<p align="center"><img src="assets/banner.png" width="720" alt="LORE — Lots Of Reconciled Engrams: the coral crab beside the block wordmark, a belief trail rising from its claw"></p>

<p align="center">
  <img src="https://img.shields.io/badge/status-beta-f59f00" alt="beta: the store migrates itself; command surfaces can still change">
  <a href="https://github.com/docwilde/LORE/releases"><img src="https://img.shields.io/github/v/release/docwilde/LORE?label=release&color=ff7f50" alt="latest release"></a>
  <img src="https://img.shields.io/badge/Claude%20Code%20%7C%20Codex%20%7C%20Antigravity%20%7C%20oh--my--pi-shared%20memory-d97757" alt="shared memory for Claude Code, Codex, Google Antigravity, and oh-my-pi">
  <img src="https://img.shields.io/badge/curated%20proposals-reviewed-2f9e44" alt="curated memory proposals require review">
  <img src="https://img.shields.io/badge/search-SQLite%20FTS5-044a64" alt="SQLite FTS5 search">
  <img src="https://img.shields.io/badge/search-no%20embeddings%20or%20API%20calls-555" alt="search uses no embeddings or API calls">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0-8a8073" alt="license"></a>
</p>

# LORE — Lots Of Reconciled Engrams

**Shared local memory for Claude Code, Codex, oh-my-pi, and Gemini via Google Antigravity.**
LORE carries curated facts across sessions, keeps citations on derived beliefs,
and makes earlier conversations searchable. Each agent loads memory through
native hooks when configured.

[Claude Code setup](#claude-code) · [Codex setup](#codex) · [Google Antigravity setup](#google-antigravity) · [oh-my-pi setup](#oh-my-pi)

> [!WARNING]
> **Beta.** Commands, caps, and configuration may change between releases.
> LORE indexes local transcripts; Claude review sends a scrubbed digest to
> the session's Anthropic endpoint. `/lore:setup` edits Claude settings.
> Hooks and model tools stage curated changes for review; the deriver writes
> beliefs directly. Sync is off until configured. Read [Data & safety](#data--safety).

LORE keeps recall separate from authority: a belief carries citations,
and relations between beliefs do not turn them into approved facts.

<p align="center"><img src="assets/session-start.png" width="620" alt="LORE session-start banner: wordmark, stats box, the crab and its belief trail"></p>

## What you get

LORE 0.62.45 returns twice as many session hits from `lore ask`, and a line
repeated across sessions takes one slot.
[Release notes](https://github.com/docwilde/LORE/releases/tag/v0.62.45)

- **Shared memory.** Claude Code, Codex, Google Antigravity, and oh-my-pi read
  capped user and project facts from the same local store. Host facts stay local.
- **Beliefs with evidence.** Query conclusions, citations, and their graph on
  demand, or enable experimental, bounded graph context. Hooks record each
  tool call's reported outcome by default; link it to a belief or a learned
  recipe as evidence. [Tool evidence](docs/tool-evidence.md)
- **Session search.** SQLite FTS5 searches indexed Claude Code, Codex,
  Antigravity, oh-my-pi, and DOXA transcripts locally: messages, commands and
  short tool outputs.
- **Team sharing.** Publish selected session summaries, project beliefs, and
  exact skill revisions to a team account. [Team sharing guide](docs/team-sharing.md)
- **File maps.** A short `path — purpose` guide to important project files.
- **AST codegraph.** Inspect Rust and Python definitions, imports, call sites,
  and module layout in the current Git worktree. [Codegraph commands](docs/manual.md#ast-codegraph)
- **Bounded pending review.** [Page through large queues](docs/pending-pages.md)
  while preserving human review of each complete, exact proposal.
- **Reviewed cleanup.** [Preview diagnostic retention and select orphaned
  codegraph snapshots](docs/retention.md) before applying a reviewed plan.
- **Learned skills.** Recipes carry outcome history and staged updates or retirement.
- **Local skill experiments.** [Compare exact pending coding skills](docs/skill-evaluation.md)
  against frozen tests before human approval. The experimental subscription
  coding adapter is disabled by default and requires an explicit budget for
  attempted calls and independent verification.
- **Cross-machine sync.** Signed hub, peer, or offline transfer, with optional
  [skill usage counters](docs/skill-usage-sync.md); off by default.
- **Project sharing pilot.** Publish reviewed beliefs, skill revisions, and
  session summaries to a project-bound team account. [Team sharing](docs/team-sharing.md)
- **Native startup hooks.** Claude Code, Codex, Google Antigravity, and
  oh-my-pi load workspace memory when a session starts.

Engine-origin labels add context, not authority. The [manual](docs/manual.md)
explains the write gates, hooks, and belief model.
Use `/lore:filemap` to inspect file maps; `LORE_FILEMAP_CAP` and
`LORE_MACHINE_CAP` bound file maps and machine memory.

## Benchmark

Ten models answered 300 synthetic questions about facts that changed over
earlier coding sessions, once with LORE 0.62.44 session search and once with
the full history pasted in. Opus, Sonnet and Haiku 5.5 and two DeepSeek models
also answered with LORE 0.62.45, Mem0 and Mem0g; the DeepSeek models were added
after the first publication. LORE 0.62.45 follows for the other models when
their usage windows reset. Questions come from the [LEDGER](https://arxiv.org/abs/2611.20927)
generator; some have no answer, and "don't know" is then right.
[Method, limits and data](docs/benchmark.md)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/benchmark/tokens-dark.svg">
  <img src="assets/benchmark/tokens.svg" width="900" alt="Bar chart of memory tokens per question for ten models. LORE 0.62.44 adds 330 to 530 tokens and LORE 0.62.45 400 to 830 for the Claude and DeepSeek models; Mem0 adds 170 to 260 and Mem0g 220 to 430; the full history adds 1,100 to 1,500 on short histories and 10,900 to 14,900 on long ones.">
</picture>

- **Tokens.** LORE 0.62.44 adds 330–530 input tokens per question, 70–73%
  fewer than the full history on short histories and 96–97% fewer on long
  ones. LORE 0.62.45 adds 552 and 831 for the Claude models and 398 and 607 for
  the DeepSeek models: 64–65% and 94–95% fewer.
- **Same evidence for every model.** Models that share a tokenizer show the same
  counts. Counts are the input the CLI or API reported minus the input with no
  memory.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/benchmark/quality-dark.svg">
  <img src="assets/benchmark/quality.svg" width="960" alt="Dot charts of accuracy, recall and precision for ten models on an axis from 40%, short and long histories: LORE 0.62.44, and for the Claude and DeepSeek models LORE 0.62.45, Mem0 and Mem0g, against the full history. On long histories LORE 0.62.44 trails the full history by 7 to 13 accuracy points and LORE 0.62.45 by 1 to 7; Mem0 and Mem0g score 64 to 67%. A third group shows six models on histories padded to 200,000 tokens: the full history falls to 69% for Haiku and 72% for GPT-6-Luna, LORE 0.62.45, whose change came from these questions, scores 84 to 92%, and Mem0 58% for the DeepSeek models.">
</picture>

- **Short histories.** LORE 0.62.44 scores at least as high as the full history
  on accuracy for every model, and higher on precision (89–98% against
  83–93%). LORE 0.62.45 stays within a point of 0.62.44 on accuracy.
- **Long histories.** The full history wins by 7–13 accuracy points against
  LORE 0.62.44. LORE 0.62.45 narrows it: Haiku 90.0% against 90.7%, Sonnet
  90.0% against 95.3%, Opus 88.0% against 95.3%, DeepSeek V4.1 Flash 89.3%
  against 90.0% and V4 Pro 87.3% against 90.7%.
- **At 200,000 tokens**, on the 96 padded questions of the run
  [below](#long-histories), LORE 0.62.45 scores 87.5–91.7% on the Claude and
  DeepSeek models and 84.4% on GPT-6-Luna; Mem0 scores 58.3% for both DeepSeek
  models. The full history scores 99.0% for Opus and 68.8% for Haiku 5.5; with
  the 21 histories weighted equally it is 7.9 points ahead for Opus (95%
  interval 0.7 to 15.0), 18.6 behind for Haiku (7.7 to 29.4) and 12.6 behind
  for GPT-6-Luna (0.2 to 25.0, borderline). The other gaps are within noise.
  Haiku's precision with the full history drops to 74.6%, against 94.0% with
  LORE. These questions shaped 0.62.45.
- **Small models gain as much as large ones.** Over all 300 questions, Haiku 5.5
  with LORE 0.62.45 scores 91.3%, as high as with the full history (91.0%) on
  8% of its tokens. With no memory every model says "don't know" and scores 27%.

Accuracy counts right answers, including a right "don't know", over all
questions. Recall counts right values over the questions that have one.
Precision counts right values over the answers that state a value. These 300
questions played no part in designing 0.62.45.

<details>
<summary>Numbers behind the charts (LORE 0.62.44 / LORE 0.62.45 / full history)</summary>

| Model | Short: 0.62.44 / 0.62.45 / full | Saved, 0.62.44 / 0.62.45 | Long: 0.62.44 / 0.62.45 / full | Saved, 0.62.44 / 0.62.45 |
|---|---:|---:|---:|---:|
| Opus 5.5 | 462 / 552 / 1,528 | 70% / 64% | 529 / 831 / 14,930 | 96% / 94% |
| Sonnet 5.5 | 462 / 552 / 1,528 | 70% / 64% | 529 / 831 / 14,930 | 96% / 94% |
| Haiku 5.5 | 462 / 552 / 1,528 | 70% / 64% | 529 / 831 / 14,930 | 96% / 94% |
| GPT-6.2-Sol | 327 / — / 1,108 | 70% / — | 379 / — / 10,902 | 97% / — |
| GPT-6.1-Terra | 327 / — / 1,108 | 70% / — | 379 / — / 10,902 | 97% / — |
| GPT-6-Luna | 327 / — / 1,108 | 70% / — | 379 / — / 10,902 | 97% / — |
| Gemini 4 Neon | 410 / — / 1,505 | 73% / — | 472 / — / 14,851 | 97% / — |
| Gemini 4 Hydrogen | 411 / — / 1,505 | 73% / — | 472 / — / 14,851 | 97% / — |
| DeepSeek V4 Pro | 334 / 398 / 1,131 | 71% / 65% | 386 / 607 / 11,128 | 97% / 95% |
| DeepSeek V4.1 Flash | 334 / 398 / 1,131 | 71% / 65% | 386 / 607 / 11,128 | 97% / 95% |

| Model | Accuracy, short | Accuracy, long | Recall, short | Recall, long | Precision, short | Precision, long |
|---|---:|---:|---:|---:|---:|---:|
| Opus 5.5 | 92.0 / 91.3 / 90.0 | 82.7 / 88.0 / 95.3 | 89.0 / 88.1 / 86.2 | 76.6 / 84.7 / 94.6 | 94.2 / 92.3 / 86.2 | 87.6 / 93.1 / 93.8 |
| Sonnet 5.5 | 93.3 / 92.7 / 93.3 | 84.7 / 90.0 / 95.3 | 90.8 / 89.9 / 90.8 | 79.3 / 86.5 / 93.7 | 96.1 / 93.3 / 90.8 | 90.7 / 93.2 / 96.3 |
| Haiku 5.5 | 92.7 / 92.7 / 91.3 | 83.3 / 90.0 / 90.7 | 89.9 / 89.9 / 88.1 | 77.5 / 86.5 / 88.3 | 96.1 / 96.1 / 88.9 | 90.5 / 96.0 / 90.7 |
| GPT-6.2-Sol | 94.0 / — / 93.3 | 84.7 / — / 94.0 | 91.7 / — / 90.8 | 79.3 / — / 92.8 | 97.1 / — / 90.8 | 90.7 / — / 94.5 |
| GPT-6.1-Terra | 92.0 / — / 88.7 | 82.7 / — / 92.0 | 89.0 / — / 84.4 | 76.6 / — / 89.2 | 94.2 / — / 84.4 | 88.5 / — / 91.7 |
| GPT-6-Luna | 86.7 / — / 84.7 | 79.3 / — / 86.7 | 81.7 / — / 78.9 | 72.1 / — / 82.0 | 89.0 / — / 83.5 | 84.2 / — / 90.1 |
| Gemini 4 Neon | 94.7 / — / 94.7 | 85.3 / — / 96.7 | 92.7 / — / 92.7 | 80.2 / — / 95.5 | 98.1 / — / 92.7 | 89.9 / — / 95.5 |
| Gemini 4 Hydrogen | 93.3 / — / 88.7 | 84.0 / — / 91.3 | 90.8 / — / 84.4 | 78.4 / — / 88.3 | 96.1 / — / 84.4 | 88.8 / — / 89.9 |
| DeepSeek V4 Pro | 92.0 / 92.0 / 87.3 | 83.3 / 87.3 / 90.7 | 89.0 / 89.0 / 82.6 | 77.5 / 83.8 / 87.4 | 94.2 / 93.3 / 82.6 | 87.8 / 92.1 / 89.8 |
| DeepSeek V4.1 Flash | 92.7 / 93.3 / 87.3 | 83.3 / 89.3 / 90.0 | 90.8 / 90.8 / 82.6 | 77.5 / 85.6 / 88.3 | 94.3 / 94.3 / 82.6 | 88.7 / 95.0 / 89.1 |

| Model, 200,000 tokens | Accuracy | Recall | Precision |
|---|---:|---:|---:|
| Opus 5.5 | 83.3 / 90.6 / 99.0 | 78.7 / 88.0 / 100.0 | 90.8 / 95.7 / 98.7 |
| Sonnet 5.5 | 83.3 / 91.7 / 96.9 | 78.7 / 89.3 / 97.3 | 90.8 / 94.4 / 97.3 |
| Haiku 5.5 | 79.2 / 87.5 / 68.8 | 73.3 / 84.0 / 62.7 | 88.7 / 94.0 / 74.6 |
| GPT-6-Luna | 78.1 / 84.4 / 71.9 | 72.0 / 80.0 / 66.7 | 83.1 / 89.6 / 80.6 |
| DeepSeek V4 Pro | 83.3 / 91.7 / 87.5 | 78.7 / 89.3 / 84.0 | 89.4 / 94.4 / 86.3 |
| DeepSeek V4.1 Flash | 83.3 / 89.6 / 86.5 | 78.7 / 86.7 / 84.0 | 89.4 / 91.5 / 85.1 |
| DeepSeek V4 Pro, Mem0 | 58.3 | 46.7 | 77.8 |
| DeepSeek V4.1 Flash, Mem0 | 58.3 | 46.7 | 76.1 |

</details>

The data is synthetic. LORE's rule to leave file reads out of search was chosen
on these questions; on 1,187 new questions Sonnet 5.5 scored 87.7% with LORE
0.62.44 and 89.4% with 0.62.45.

### Against Mem0 and Mem0g

[Mem0](https://github.com/mem0ai/mem0) 1.0.11 and Mem0g, its graph variant,
stored the same histories: gpt-4.1-mini extracted the facts, and Neo4j held
Mem0g's graph. Opus, Sonnet and Haiku 5.5 answered from Mem0's 10 memories
closest to the question, plus Mem0g's 5 top relations, with the same prompt;
DeepSeek V4 Pro and V4.1 Flash answered the same evidence later.
Mem0 and Mem0g each ran once as shipped and once with a coding extraction prompt, as LEDGER
did for Mem0. The coding prompt was added after the shipped results were
seen; the charts show it.
[Setup and limits](docs/benchmark.md#mem0-and-mem0g)

- **LORE 0.62.45 scores 24–27 points higher.** Over all 300 questions LORE
  scored 89.7–91.3%, Mem0 65.3–66.0% and Mem0g 64.0–66.0% with the coding
  prompt, and 61.0–63.0% as shipped. LORE was right where Mem0 was wrong on
  85–90 questions, the reverse on 10–15 (sign test, p < 10⁻¹²).
- **Mem0 loses earlier values.** It rewrites a memory in place when a fact
  changes, so it answered 3–7 of the 54 questions about a value before its
  change; LORE answered 45–47. Its other misses split about evenly between
  a wrong value and a false "don't know", where the value is not among the
  memories it returns.
- **The graph adds nothing measurable.** Mem0g and Mem0 differ by at most 10
  questions either way (p > 0.28). Mem0g makes 6.6–6.9 model calls per stored
  session against Mem0's 2.0–2.2, and one more per question.
- **Mem0 sends fewer tokens and pays to store.** For the Claude models Mem0
  adds 222–263 memory tokens per question and Mem0g 309–431, against LORE
  0.62.45's 552–831; DeepSeek's tokenizer counts 168–197, 220–293 and 398–607.
  Storing 1,000 sessions costs Mem0 $1.75 and Mem0g $3.25 at gpt-4.1-mini
  prices; LORE's session index makes no model call.
- **On padded histories** of 10,000 to 400,000 tokens, Mem0 with the coding
  prompt scored 53.1–65.6% for the DeepSeek models, 19–30 points below LORE
  0.62.44 at every size. [Long histories](#long-histories)

<details>
<summary>Numbers behind the comparison</summary>

| Model | Measure | LORE 0.62.45 | Mem0 | Mem0g | Mem0, coding prompt | Mem0g, coding prompt | Full history |
|---|---|---:|---:|---:|---:|---:|---:|
| Opus 5.5 | Accuracy, all 300 | 89.7 | 61.7 | 63.0 | 65.7 | 66.0 | 92.7 |
| Opus 5.5 | Accuracy, long histories | 88.0 | 61.3 | 62.7 | 66.7 | 66.0 | 95.3 |
| Opus 5.5 | Recall, all 300 | 86.4 | 47.7 | 49.5 | 53.2 | 53.6 | 90.5 |
| Opus 5.5 | Precision, all 300 | 92.7 | 82.0 | 76.2 | 81.8 | 80.3 | 90.0 |
| Opus 5.5 | Earlier values, of 54 | 45 | 5 | 7 | 3 | 5 | 50 |
| Opus 5.5 | False "don't know" | 16 | 92 | 77 | 77 | 73 | 0 |
| Sonnet 5.5 | Accuracy, all 300 | 91.3 | 61.7 | 62.7 | 66.0 | 65.7 | 94.3 |
| Sonnet 5.5 | Accuracy, long histories | 90.0 | 61.3 | 62.7 | 66.0 | 65.3 | 95.3 |
| Sonnet 5.5 | Recall, all 300 | 88.2 | 47.7 | 49.1 | 54.5 | 54.5 | 92.3 |
| Sonnet 5.5 | Precision, all 300 | 93.3 | 75.5 | 70.1 | 76.9 | 70.2 | 93.5 |
| Sonnet 5.5 | Earlier values, of 54 | 45 | 5 | 5 | 4 | 4 | 51 |
| Sonnet 5.5 | False "don't know" | 12 | 81 | 66 | 66 | 52 | 3 |
| Haiku 5.5 | Accuracy, all 300 | 91.3 | 61.3 | 62.3 | 65.3 | 64.0 | 91.0 |
| Haiku 5.5 | Accuracy, long histories | 90.0 | 60.7 | 62.0 | 66.0 | 64.0 | 90.7 |
| Haiku 5.5 | Recall, all 300 | 88.2 | 47.3 | 48.6 | 53.6 | 51.8 | 88.2 |
| Haiku 5.5 | Precision, all 300 | 96.0 | 80.6 | 78.1 | 79.7 | 78.6 | 89.8 |
| Haiku 5.5 | Earlier values, of 54 | 46 | 4 | 5 | 3 | 3 | 49 |
| Haiku 5.5 | False "don't know" | 18 | 91 | 83 | 74 | 77 | 5 |
| DeepSeek V4 Pro | Accuracy, all 300 | 89.7 | 61.0 | 62.0 | 66.0 | 64.3 | 89.0 |
| DeepSeek V4 Pro | Accuracy, long histories | 87.3 | 60.7 | 62.0 | 66.7 | 64.0 | 90.7 |
| DeepSeek V4 Pro | Recall, all 300 | 86.4 | 46.8 | 48.2 | 53.6 | 52.7 | 85.0 |
| DeepSeek V4 Pro | Precision, all 300 | 92.7 | 81.1 | 72.6 | 80.3 | 74.4 | 86.2 |
| DeepSeek V4 Pro | Earlier values, of 54 | 46 | 4 | 5 | 4 | 5 | 48 |
| DeepSeek V4 Pro | False "don't know" | 16 | 93 | 74 | 73 | 67 | 3 |
| DeepSeek V4.1 Flash | Accuracy, all 300 | 91.3 | 61.3 | 61.7 | 65.7 | 65.7 | 88.7 |
| DeepSeek V4.1 Flash | Accuracy, long histories | 89.3 | 60.7 | 61.3 | 65.3 | 65.3 | 90.0 |
| DeepSeek V4.1 Flash | Recall, all 300 | 88.2 | 47.3 | 48.2 | 53.6 | 54.1 | 85.5 |
| DeepSeek V4.1 Flash | Precision, all 300 | 94.6 | 79.4 | 72.1 | 79.2 | 77.3 | 85.8 |
| DeepSeek V4.1 Flash | Earlier values, of 54 | 47 | 5 | 5 | 4 | 5 | 48 |
| DeepSeek V4.1 Flash | False "don't know" | 15 | 89 | 74 | 72 | 68 | 3 |
| Claude models | Memory tokens, short / long | 552 / 831 | 204 / 276 | 291 / 433 | 222 / 263 | 309 / 431 | 1,528 / 14,930 |
| DeepSeek models | Memory tokens, short / long | 398 / 607 | 153 / 205 | 205 / 296 | 168 / 197 | 220 / 293 | 1,131 / 11,128 |
| Every model | Model calls per stored session | 0 | 2.02 | 6.62 | 2.17 | 6.85 | — |
| Every model | Extra model calls per question | 0 | 0 | 1 | 0 | 1 | 0 |
| Every model | Storing cost per 1,000 sessions | $0 | $1.60 | $3.09 | $1.75 | $3.25 | — |

</details>

### Long histories

Eight models answered the same 96 questions with each history padded to
10,000, 100,000, 200,000 and 400,000 tokens; Opus 5.5 so far up to 200,000.
The padding is neutral filler: Python standard-library files, command output
and edits that state no fact. Facts, changes and questions stay the same at
every size. LORE indexed and reviewed each padded history and answered with
the beliefs and session hits of `lore ask`; the full-history condition pasted
all of it. For the DeepSeek models, Mem0 with the coding prompt stored the
same padded histories. [Method, tests and
limits](docs/benchmark.md#long-histories)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/benchmark/long-dark.svg">
  <img src="assets/benchmark/long.svg" width="960" alt="Line charts of accuracy against history size for Opus 5.5, Sonnet 5.5, Haiku 5.5, GPT-6-Luna, Gemini 4 Neon, Gemini 4 Hydrogen, DeepSeek V4 Pro and DeepSeek V4.1 Flash. With the full history, Haiku falls from 92% to 51% between 10,000 and 400,000 tokens and Luna from 80% to 72% at 200,000; Opus reaches 99% and the DeepSeek models stay at 86 to 91%. LORE 0.62.45 holds the Claude, Gemini and DeepSeek models at 87.5 to 93.8% and GPT-6-Luna at 82 to 88%; LORE 0.62.44 at 73 to 89%. Mem0 scores 64 to 66% at 10,000 tokens and 53 to 54% at 400,000 for the DeepSeek models. The Gemini models have the full history at 10,000 tokens only, GPT-6-Luna up to 200,000.">
</picture>

- **The full history degrades, but not for every model.** From 10,000 to
  400,000 tokens Haiku 5.5 fell from 91.7% to 51.0%; GPT-6-Luna fell from
  80.2% to 71.9% at 200,000. Opus 5.5 reached 99.0%, Sonnet 5.5 stayed at
  93–97% and the DeepSeek models at 86.5–90.6%.
- **LORE 0.62.45 holds 87.5–93.8% on the Claude, Gemini and DeepSeek models**
  and 82.3–87.5% on GPT-6-Luna, with about 1,200 tokens of evidence. At
  400,000 tokens Haiku 5.5 scores 90.6% against 51.0%. The DeepSeek models
  match the full history at every size, within noise, on 0.3% of its tokens at
  400,000. Sonnet 5.5 trails it by 2–7 points and Opus 5.5 by 8–9 points at
  100,000 and 200,000 tokens, outside the noise.
- **Mem0 trails LORE and the full history at every size.** For the DeepSeek
  models it scored 63.5–65.6% at 10,000 tokens and 53.1–54.2% at 400,000:
  19–30 points below LORE 0.62.44 and 23–37 below the full history. Only its
  drop at 400,000 is outside the noise (−11.7 and −10.7 points, 95% intervals
  ending at −1.1 and −0.5, uncorrected). Both models read the same memories,
  stored once per size after the tests were fixed.
- **These questions shaped 0.62.45.** Repeated filler lines had pushed the
  hits that held the answer out of 0.62.44's 12 + 6 slots. Its gain of 7–9
  points here is therefore exploratory. On 1,187 questions not used to design
  it, Sonnet 5.5 rose from 87.7% to 89.4% (p = 0.013).
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/benchmark/padded-tokens-dark.svg">
  <img src="assets/benchmark/padded-tokens.svg" width="900" alt="Bar chart of evidence tokens per question at 10,000, 100,000, 200,000 and 400,000 tokens of history. LORE 0.62.45 uses 745 to 1,247 tokens, LORE 0.62.44 489 to 641; the full history uses the whole history, up to 398,606 tokens, so LORE saves 92% to 99.7%.">
</picture>

- **Tokens as the history grows.** LORE 0.62.45's evidence levels off at about
  1,200 tokens: 92% fewer than the full history at 10,000 tokens, 99.7% fewer
  at 400,000.
- **Tests fixed before the run**, with 0.62.44 up to 200,000 tokens: pooled
  over Sonnet 5.5, Haiku 5.5 and GPT-6-Luna, the full history's fall holds (−10.3 points, 95%
  interval −14.5 to −6.1). That LORE stays within 8 points, and that its gap to
  the full history closes, are not confirmed.

<details>
<summary>Numbers behind the chart (accuracy, %)</summary>

| Model | Evidence | 10,000 tokens | 100,000 tokens | 200,000 tokens | 400,000 tokens |
|---|---|---:|---:|---:|---:|
| Opus 5.5 | LORE 0.62.45 | 89.6 | 89.6 | 90.6 | — |
| Opus 5.5 | LORE 0.62.44 | 85.4 | 82.3 | 83.3 | — |
| Opus 5.5 | Full history | 93.8 | 99.0 | 99.0 | — |
| Sonnet 5.5 | LORE 0.62.45 | 89.6 | 89.6 | 91.7 | 90.6 |
| Sonnet 5.5 | LORE 0.62.44 | 87.5 | 82.3 | 83.3 | 80.2 |
| Sonnet 5.5 | Full history | 95.8 | 96.9 | 96.9 | 92.7 |
| Haiku 5.5 | LORE 0.62.45 | 91.7 | 90.6 | 87.5 | 90.6 |
| Haiku 5.5 | LORE 0.62.44 | 85.4 | 81.2 | 79.2 | 79.2 |
| Haiku 5.5 | Full history | 91.7 | 84.4 | 68.8 | 51.0 |
| GPT-6-Luna | LORE 0.62.45 | 87.5 | 84.4 | 84.4 | 82.3 |
| GPT-6-Luna | LORE 0.62.44 | 82.3 | 76.0 | 78.1 | 72.9 |
| GPT-6-Luna | Full history | 80.2 | 81.2 | 71.9 | — |
| Gemini 4 Neon | LORE 0.62.45 | 92.7 | 91.7 | 93.8 | 93.8 |
| Gemini 4 Neon | LORE 0.62.44 | 88.5 | 82.3 | 84.4 | 83.3 |
| Gemini 4 Neon | Full history | 97.9 | — | — | — |
| Gemini 4 Hydrogen | LORE 0.62.45 | 91.7 | 91.7 | 92.7 | 92.7 |
| Gemini 4 Hydrogen | LORE 0.62.44 | 87.5 | 82.3 | 83.3 | 82.3 |
| Gemini 4 Hydrogen | Full history | 92.7 | — | — | — |
| DeepSeek V4 Pro | LORE 0.62.45 | 90.6 | 89.6 | 91.7 | 91.7 |
| DeepSeek V4 Pro | LORE 0.62.44 | 87.5 | 82.3 | 83.3 | 82.3 |
| DeepSeek V4 Pro | Mem0, coding prompt | 65.6 | 61.5 | 58.3 | 54.2 |
| DeepSeek V4 Pro | Full history | 88.5 | 90.6 | 87.5 | 90.6 |
| DeepSeek V4.1 Flash | LORE 0.62.45 | 91.7 | 89.6 | 89.6 | 91.7 |
| DeepSeek V4.1 Flash | LORE 0.62.44 | 86.5 | 82.3 | 83.3 | 82.3 |
| DeepSeek V4.1 Flash | Mem0, coding prompt | 63.5 | 63.5 | 58.3 | 53.1 |
| DeepSeek V4.1 Flash | Full history | 90.6 | 89.6 | 86.5 | 86.5 |
| Every model | No memory | 21.9 | 21.9 | 21.9 | 21.9 |
| | LORE 0.62.45 evidence, tokens | 745 | 1,200 | 1,247 | 1,220 |
| | LORE 0.62.44 evidence, tokens | 489 | 611 | 641 | 641 |
| | Mem0 evidence, tokens | 177 | 184 | 185 | 187 |
| | Full history, tokens | 9,651 | 99,229 | 199,372 | 398,606 |

— not measured. GPT-6-Luna at 400,000 tokens and the Gemini models above 10,000
have no full history: the history is over Luna's context window and over
Antigravity's message limit.

</details>

The question comes before the history in the prompt, as in the run above, so
with the full history the model reads up to 400,000 tokens between the question
and its answer; that favours LORE more as the history grows. Sizes are o200k
tokens; Claude models read about 1.5 times as many, DeepSeek 1.06 times. The
DeepSeek models answered through the DeepSeek API at low reasoning effort, the
others through their CLIs. Opus 5.5 at 400,000 tokens and
GPT-6.2-Sol follow when their usage windows reset. The 400,000-token history,
about 416,000 of GPT-6-Luna's tokens, is over its 272,000-token context window,
and Antigravity cuts the Gemini models' prompts above about 190 KB, so those
sizes have no full history.

## Install

### Claude Code

Install Rust if you need to build the native carrier. [Rust installation](https://rustup.rs)

In a Claude Code session, run these commands in order.

```text
/plugin marketplace add docwilde/LORE
/plugin install lore@lore
/lore:setup
```

The first `/lore:setup` builds the native carrier in a private disk cache
when a compatible `lore-rs` is unavailable. Hooks use the installed carrier and never build during
startup. From a checkout, use `./task build` or `./task install`.
The carrier may use a newer patch release within the plugin’s major/minor
version; preview versions require an exact match.
`./task install` places `lore-rs` and `lore` in `~/.local/bin` by default;
keep that directory on `PATH`. Run setup after a plugin update so hooks have
a compatible carrier before the next session starts.

Native CLI, hooks, MCP and DOXA share saved caps, stage switches, review
model preferences, context refresh and sync transport settings from
`${CLAUDE_CONFIG_DIR:-$HOME/.claude}/settings.json`. Process environment
overrides saved values, including explicit empty values. A custom store
uses only process overrides unless it belongs to the chosen settings
directory. Store paths and identity remain process configuration. Saved credentials require a private, owned settings file.

`/lore:setup` walks each `/lore:doctor` finding behind its own confirmation: disabling Claude Code's built-in auto-memory, adding the permission allowlist, porting existing entries, priming the session index.

**First run:** review only looks forward, so run `/lore:backfill project` once to derive existing sessions into the belief store.

### Codex

With Rust and the Codex CLI installed, build the native carrier and install
the LORE plugin from your terminal.

```sh
git clone https://github.com/docwilde/LORE.git
cd LORE
./task install
codex plugin marketplace add docwilde/LORE
codex plugin add lore@lore
```

Open Codex in your project and use `/hooks` to review and trust the LORE
hooks, then start a fresh session. Review them again after a plugin update
changes them. [Codex hook trust](https://learn.chatgpt.com/docs/hooks#review-and-trust-hooks)

| Hook | What it does |
|---|---|
| `SessionStart` | loads the shared user and project memory on startup, resume, clear, compact and fork |
| `UserPromptSubmit` | adds graph context to a prompt when `LORE_GRAPH_CONTEXT=1` |
| `PreCompact`, `SessionEnd` | review the session for lasting facts and beliefs through `codex` itself; `LORE_DISABLE_REVIEW=1` turns this off |
| `PostToolUse` | records tool outcomes; `LORE_TOOL_EVIDENCE=0` turns this off |

The hooks use the installed `lore-rs` and never build it, so keep
`~/.local/bin` on `PATH`. Set `LORE_ROOT` if your shared store lives outside
`~/.claude/lore`.

#### Recall past sessions

Run `lore index` to index local Codex, Claude Code, oh-my-pi, and DOXA transcripts. Use
`lore search "terms" --all` to find a match and `lore session <id>` to read it.
Indexing and search stay local and use SQLite FTS5.

Interactive CLI writes can apply directly. Hook and model writers stage
proposals for review with `lore pending`.

#### Install the local skill

From the checkout, link the [Codex skill](codex/skills/lore/SKILL.md) to give
Codex instructions for explicit recall and memory writes.

```sh
mkdir -p "${CODEX_HOME:-$HOME/.codex}/skills"
ln -s "$(pwd)/codex/skills/lore" "${CODEX_HOME:-$HOME/.codex}/skills/lore"
```

#### Optional: MCP tools

The skill reaches LORE through its CLI, and the plugin needs no MCP server. To
give Codex LORE's memory, belief, evidence and session search as MCP tools as
well, register the server:

```sh
codex mcp add lore --env LORE_ENGINE=codex -- \
  "$HOME/.local/bin/lore-rs" mcp --engine codex
```

Run `codex mcp list` to check the registration. The MCP tool `lore_remember`
always stages a proposal.

### Google Antigravity

With Rust and the Antigravity CLI (`agy`) installed, build LORE and install the
standalone plugin. Keep `agy` and the native `lore-rs` carrier on `PATH`. The
carrier installs to `~/.local/bin` by default.

```sh
git clone https://github.com/docwilde/LORE.git
cd LORE
./task install
agy plugin install "$PWD/antigravity"
```

Start a new Gemini conversation with one workspace open. Use the same LORE store
as your other agents. Set `LORE_ROOT` if you keep the store outside `~/.claude/lore`.

| Native hook | What it does |
| --- | --- |
| `SessionStart` | Loads the shared user and workspace memory into a new conversation, and reviews finished conversations in the background. |
| `Stop` | Indexes scrubbed user and assistant messages locally when the agent is idle. |
| `PostToolUse` | Records reported tool outcomes for later review. |

Use `lore search "terms"` from the workspace to find indexed messages and tool
calls. Start a fresh conversation to load an updated snapshot. Antigravity may retain the
startup context in its own history. Set `LORE_DISABLE_INJECT=1` to turn off
startup memory, `LORE_DISABLE_INDEX=1` to turn off transcript indexing, or
`LORE_TOOL_EVIDENCE=0` to turn off tool evidence recording. [Tool evidence guide](docs/tool-evidence.md)

### oh-my-pi

With Rust and oh-my-pi (`omp`) installed, build LORE and link the plugin in
[`omp/`](omp). Keep the native `lore-rs` carrier on `PATH`, or set `LORE_RS`
to its path. The carrier installs to `~/.local/bin` by default.

```sh
git clone https://github.com/docwilde/LORE.git
cd LORE
./task install
omp plugin install "$PWD/omp"
```

`omp plugin install` links the folder, so the plugin follows the checkout. New
sessions load the extension [`omp/lore.ts`](omp/lore.ts) and the `lore` skill.
Run `omp plugin list` to check the link. LORE is tested against oh-my-pi 19.6.0.

The extension handles these oh-my-pi events. Reviews, the session index and
tool evidence cover the main agent's session and leave Task subagents out.

| Event | What it does |
| --- | --- |
| `before_agent_start` | loads the shared user and project memory with the first prompt, and again after a clear, a compaction or a move to another session; adds graph context to each prompt when `LORE_GRAPH_CONTEXT=1` |
| `session_before_compact` | reviews the session before compaction |
| `session_shutdown`, `session_switch`, `session_branch` | reviews the session that ended or was left behind |
| `tool_result` | records the call's reported outcome; `LORE_TOOL_EVIDENCE=0` turns this off |

A review runs in the background through `omp` itself, with oh-my-pi's
default model and without tools. The default model can belong to another
provider than the session's. `LORE_OMP_MODEL` names another model,
`LORE_OMP_BIN` another `omp` executable, and `LORE_DISABLE_REVIEW=1` turns
reviews off. [Who reviews](docs/manual.md#who-reviews)

#### Recall past sessions

`lore index` reads oh-my-pi sessions from `~/.omp/agent/sessions`, and
follows `OMP_PROFILE`, `PI_CODING_AGENT_DIR` and `XDG_DATA_HOME` as oh-my-pi
does. Set `LORE_OMP_SESSIONS_DIR` to read another folder. Use
`lore search "terms" --all` to find a match and `lore session <id>` to read
it; oh-my-pi sessions keep their own ids.

Commands the agent runs in oh-my-pi carry `PI_SESSION_ID`, so LORE treats
their writes as interactive: `lore memory add` applies directly. A review
stages its proposals for `lore pending`.

#### The `lore` skill

The plugin's [skill](omp/skills/lore/SKILL.md) tells the agent how to read
the snapshot, add memory, check staged proposals, search past sessions, and
ask LORE a question from its beliefs. It runs the carrier through
`LORE_RS`, the checkout's `bin/lore`, or `lore-rs` on `PATH`, in that order.

### Windows

Native Windows is not supported yet. The `bin/lore` launcher and `./task`
require a POSIX shell, and the Rust carrier uses Unix file and process APIs.
CI checks Linux and macOS, but not Windows.

[WSL 2](https://learn.microsoft.com/windows/wsl/install) is the practical
route to try on a Windows machine: install Rust and run LORE and its Claude
Code or Codex integration inside the same Linux
distribution. Keep the checkout and LORE store in the distribution's Linux
filesystem (for example, under `~/`), then follow the install steps above.
This WSL 2 setup has not been verified in LORE CI; see the
[platform notes](docs/manual.md#platform-support) before relying on it.

## Memory and graph context

Claude Code refreshes curated memory on prompt submission when its content
changes by default (`LORE_REFRESH_ON_CHANGE=0` opts out). Codex and Antigravity
load startup snapshots. oh-my-pi loads the snapshot with the first prompt, and
again after a clear, a compaction or a move to another session. Read back
current memory with `lore memory show` or the MCP tool `lore_memory_list`
where the server is configured.

Replacements and removals require a unique `--match`. Empty or whitespace-only
replacement text is refused; use `memory remove` to delete an entry:

```sh
lore memory replace --scope project --match "old wording" "replacement fact"
lore memory remove --scope project --match "obsolete fact"
```

An absent entry reports `match_not_found`; multiple matches report
`match_ambiguous`.

Graph context is experimental and off by default. Enable it in the shared
settings with `lore config set LORE_GRAPH_CONTEXT 1`. Its defaults are a
1,200-character budget (`LORE_GRAPH_CONTEXT_CAP`) and one relation hop
(`LORE_GRAPH_CONTEXT_HOPS`). The Claude Code prompt hook injects the bounded
block. In Codex, the plugin's `UserPromptSubmit` hook retrieves graph
context on prompts, and in oh-my-pi the extension does the same before each
prompt. Startup memory stays available if graph retrieval fails.
With graph context enabled, `lore graph context --prompt "topic terms"` reads
the block explicitly. `lore graph stats`, `lore graph neighbours <id>`, and the
MCP tool `lore_belief_neighbours` support on-demand inspection and traversal.
Graph-retrieved beliefs retain their own evidence and citation status.

## Short answers

LORE can ask the model to keep its replies short. This is off by default:

```sh
lore config set LORE_SHORT_ANSWERS 1        # short, whole sentences
lore config set LORE_SHORT_ANSWERS caveman  # fragments: "Tests red. Fixed, 214 pass."
lore config unset LORE_SHORT_ANSWERS        # off
```

It changes only what the model says to you. Code, commit messages, documents,
security warnings and questions before an irreversible step stay as they are.
Claude Code switches it on from the next prompt, Codex, Antigravity and
oh-my-pi from the next session. To switch it off in an open session, restart that session. In one run of 8 questions with Claude Sonnet 5.5, the replies
had 30% fewer tokens with `1` and 38% fewer with `caveman`. Coding sessions
save less, because most of their output is tool calls and code.

## Review and cleanup

Startup and refresh snapshots keep curated memory available when a pending
scan fails, reporting the pending count as unknown with a diagnostic code.
`lore pending` falls back to a bounded page when the ordinary listing is too
large. Request pages explicitly and inspect a selected proposal with:

```sh
lore pending page --limit 50
lore pending page --limit 50 --cursor '<next_cursor>'
lore pending show PROPOSAL_ID
```

Follow `next_cursor` until `has_more` is false; a page can have no visible
items and still have more to scan. Changed queues or expired cursors require
a fresh first page. Full-queue operations retain their 4,096-entry bound.
Approval and rejection still require human review of the complete current
proposal, bound to its exact bytes and file identity. See the
[pending page workflow](docs/pending-pages.md).

Preview cleanup with `lore trace retention-plan` or
`lore codegraph cleanup-plan`. Manual application requires human review of a
plan whose complete inventory and file proofs still match. Trace cleanup
protects recent captures and referenced evidence; codegraph cleanup removes
only the orphan snapshots explicitly selected by the owner. Automatic trace
retention is off by default; opt in with
`lore config set LORE_DIAGNOSTIC_RETENTION 1`. See
[retention and reviewed cleanup](docs/retention.md) for policies and application.

## Sync — one memory on every machine

Sync is **off until configured**. LORE records portable changes in a local
operation log; a configured transport moves signed operations between
machines. Unverified operations go to pending review; class-specific merge
rules preserve alternatives or stage conflicting content. Machine memory
stays on its own host.

- **Hub:** push and pull through the private `lore-hub` service, which stores operations without interpreting them.
- **Direct peer:** exchange operations between two machines without a hub.
- **Offline bundle:** `lore sync export` and `lore sync import` transfer signed memory, beliefs, file maps, proposals, and skills by file. Bundles exclude transcripts, session indexes, and credentials.

```sh
lore sync status                 # local state; no network call
lore sync login <token>          # hub authentication
lore sync                        # pull, then push
lore sync bootstrap              # initialize a new machine
lore sync export <new-file>      # create an offline bundle
lore sync import <file>          # verify and merge a bundle
lore sync resign --apply         # sign this machine's own backlog with the current key
lore sync seed --apply           # back-fill ops for state older than the log itself
```

Machines must share `LORE_SYNC_HMAC_KEY` to verify operations. You can choose
which data classes sync; see the [manual](docs/manual.md#sync--one-memory-on-every-machine)
for setup and the [protocol](docs/sync-protocol.md) for the wire format.

[Skill usage sync](docs/skill-usage-sync.md) is separately off by default.
Enable it on each participating machine with `lore sync classes +skill_usage`,
then run `lore sync seed --apply`. Signed per-author `uses`, `ok`, and `fail`
counters merge without double counting and preserve resets. Existing totals
stay local as a baseline; later increases can sync over the network or in
offline bundles. Reasons and review evidence stay local. Shared counts help
rank recipes; skill updates and retirement still require human review of an
exact proposal.

Signed historical belief operations with missing UID references are kept in
the log as quarantined data and shown by `lore sync status`; they do not enter
curated memory. A fresh direct-peer pull can replay a retained signed log when
an older hub copy cannot be replaced.

## Data & safety

- **Search stays local.** Indexing needs no embeddings or API calls.
- **Claude review uses the session's Anthropic endpoint.** LORE scrubs likely secrets before sending a digest.
- **oh-my-pi review uses oh-my-pi's default model.** That model can belong to another provider than the session's; `LORE_OMP_MODEL` picks one.
- **Derived beliefs are written without approval.** The [read gate](docs/manual.md#the-belief-gate-sits-on-read-not-on-write) limits when they can influence an agent.
- **The write gate is advisory.** Interactive CLI calls can write curated memory directly; hook/model callers stage proposals. `LORE_WRITE_GATE=off` bypasses CLI staging and is not a security boundary.
- **Sync is opt-in.** Configured transports can carry memory, beliefs, proposals, skills, and selected scrubbed session text; treat the destination as private storage.
- **Setup changes Claude settings with confirmation.** `lore teardown` reverses those changes.

## DOXA — the native terminal

LORE provides a canonical **Rust module** for
[DOXA](https://github.com/docwilde/doxa): memory, beliefs, review, context and
session search share the existing files, SQLite store and signed sync log.
See the [native core guide](docs/native-core.md) for build commands and contracts.
The standalone CLI, provider hooks, MCP, review, and sync transports use
this native core. The Python `lore_core`
[library](docs/manual.md#lore_core-as-a-library) remains a compatibility reference
and interoperability test oracle.

## Reference

- **Manual** — commands, configuration, hooks, and store mechanics: [`docs/manual.md`](docs/manual.md)
- **Maintenance** — [large pending queues](docs/pending-pages.md), [retention and reviewed snapshot cleanup](docs/retention.md), and [optional skill usage sync](docs/skill-usage-sync.md)
- **Design rationale** — [`docs/user-model-channel-separation.md`](docs/user-model-channel-separation.md), [`docs/memory-proposal-quality.md`](docs/memory-proposal-quality.md), [`docs/write-gate.md`](docs/write-gate.md)
- **Sync** — the wire contract in [`docs/sync-protocol.md`](docs/sync-protocol.md), the design and merge rules in [`docs/plans/sync.md`](docs/plans/sync.md)
- **Plans** — [maintenance work](docs/plans/maintenance.md), [Harness² adaptations](docs/plans/harness2-adaptations.md)
- **[CHANGELOG.md](CHANGELOG.md)** — release notes, newest first

## Lineage

Curated memory follows the [Hermes Agent](https://hermes-agent.nousresearch.com/docs/user-guide/features/memory)
pattern: hard caps, a reviewer that proposes but never applies, and stable
context with change-detected refresh in Claude Code and startup snapshots in
Codex, Antigravity and oh-my-pi. The belief layer uses [Honcho](https://github.com/plastic-labs/honcho)'s
deriver/dreamer/dialectic split, stored locally in SQLite.

The name means the accumulated knowledge of a craft — and, coincidentally, Data's brother in TNG. The logo's amber is a positronic wink at that.

## License

[AGPL-3.0](LICENSE) for everyone, including commercial use. A [commercial license](LICENSE-COMMERCIAL.md) is available where those terms don't fit. "LORE" and its mark are [reserved](TRADEMARK.md).
