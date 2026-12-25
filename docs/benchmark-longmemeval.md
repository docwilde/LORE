# Benchmark: LongMemEval_S

[LongMemEval](https://arxiv.org/abs/2410.10813) (Wu et al., ICLR 2025) asks
questions about a user's earlier chats with an assistant. In its LongMemEval_S set, each of the
500 questions comes with its own history: 38–62 chat sessions, about 103,000
tokens (o200k). This page reports two runs on all 500 questions.

- **LORE 0.62.53, answered on 24 December 2026.** Six models answered every
  question twice: once from one `lore ask` (one-shot), and once by running
  `lore search`, `lore session` and `lore ask` themselves (multi-turn).
  Sonnet 5.6 and Opus 5.6 also answered with the full history; for the other
  four models it is the earlier run's. Mem0 answered every question too, from
  10 and from 30 memories, and two more arms take LORE apart: plain keyword
  search (BM25) and LORE one-shot without its beliefs.
  The numbers, and every verdict by question id, are in
  [`benchmark/2026-12-longmemeval-0.62.53.json`](benchmark/2026-12-longmemeval-0.62.53.json).
- **LORE 0.62.50, answered on 21–23 December 2026** (the
  [earlier run](#earlier-run-lore-06250)). Seven models answered from one
  `lore ask` and with no memory, and six of them with the full history; Mem0
  and three LORE variants ran on parts of the questions. Its data is in
  [`benchmark/2026-12-longmemeval.json`](benchmark/2026-12-longmemeval.json).

LongMemEval tests recall from chats with an assistant, not coding work. LORE
was built for coding sessions. See the [limits](#limits).

## Results with LORE 0.62.53

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../assets/benchmark/longmemeval-0.62.53-dark.svg">
  <img src="../assets/benchmark/longmemeval-0.62.53.svg" width="900" alt="Bar chart of accuracy on the 500 LongMemEval_S questions for six models, sorted by multi-turn: Mem0 at 30 memories 64.0 to 77.2%, keyword search (BM25) 70.8 to 82.6%, LORE 0.62.53 one-shot 71.6 to 88.0%, multi-turn 67.4 to 98.8%, and the same model's full history: Sonnet 5.6 97.2%, Opus 5.6 98.8%, Haiku 5.5 83.4%, GPT-6.2-Sol 93.8%, GPT-6-Luna 74.6%, DeepSeek V4.1 Flash 1214 89.2%.">
</picture>

- **One `lore ask` of LORE 0.62.53 scores 71.6–88.0%,** against 45.8–56.2%
  for LORE 0.62.50 in the earlier run. The four models in both runs answered
  129–151 more questions right (153–170 gained, 8–24 lost; p < 10⁻²³ for
  each).
- **Running `lore` itself helps five of the six models.** Against one-shot,
  multi-turn gained 57–63 questions and lost 3–7 for Sonnet 5.6, Opus 5.6 and
  DeepSeek V4.1 Flash 1214 (p < 10⁻¹¹), 59 against 23 for Haiku 5.5
  (p = 8.7 × 10⁻⁵) and 44 against 24 for GPT-6.2-Sol (p = 0.021; 0.056 on the
  448 unseen questions). GPT-6-Luna got worse: 32 gained, 53 lost (p = 0.029;
  0.14 on the unseen questions). See [why](#why-gpt-6-luna-got-worse).
- **Sonnet 5.6 and Opus 5.6 reach 98.0% and 98.8% multi-turn,** 438 and 442
  of the 448 unseen questions, and 97.2% and 98.8% with their own full
  history.
- **For four models, multi-turn shows no significant difference from the
  same model's full history:** Sonnet 5.6 (9 questions right only
  multi-turn, 5 only with the full history, p = 0.42), Opus 5.6 (3 and 3,
  p = 1), Haiku 5.5 (44 and 47, p = 0.83) and DeepSeek (28 and 20, p = 0.31),
  at 9.4–20.5% of the full history's tokens. No significant difference is
  not proof that the two are equal: a difference of a few questions would
  not show in a test of this size. GPT-6.2-Sol and GPT-6-Luna stay below
  their full history (8 against 39 and 37 against 73).
- **One-shot is clearly below the full history** for every model but
  GPT-6-Luna (p ≤ 0.00013; GPT-6-Luna 42 against 57, p = 0.16).
- **Plain keyword search of the same size scores 70.8–82.6%,** and one-shot
  LORE beats it for four of the six models. Mem0 scores 65.6–74.0% from 10
  memories and 64.0–77.2% from 30, below both for every model. See
  [what LORE's parts add](#what-lores-parts-add) and
  [against Mem0](#against-mem0).
- **One-shot sends 97.1% fewer tokens than the full history:** 3,017 o200k
  tokens per question against 103,705, the same for every model. Multi-turn
  sends 3.2–7.0 times as many as one-shot, because every model call resends
  the conversation, and 79.5–90.6% fewer than the full history. See
  [tokens](#tokens-per-question).
- **The 448 questions not seen before the runs** give the same picture: every
  arm of this run within 1.0 points of its score on all 500, Mem0 at 10
  memories within 1.5.

| Model | Mem0, 10 memories | Mem0, 30 memories | Keyword search (BM25) | LORE one-shot | LORE multi-turn | Full history | LORE 0.62.50, earlier run |
|---|---:|---:|---:|---:|---:|---:|---:|
| Sonnet 5.6 | 72.4% (362) | 74.0% (370) | 80.4% (402) | 86.4% (432) | 98.0% (490) | 97.2% (486) | 55.4% (277) ² |
| Opus 5.6 | 74.0% (370) | 77.2% (386) | 82.6% (413) | 88.0% (440) | 98.8% (494) | 98.8% (494) | 56.2% (281) ² |
| Haiku 5.5 | 66.4% (332) | 64.0% (320) | 72.8% (364) | 75.6% (378) | 82.8% (414) | 83.4% (417) ¹ | 45.8% (229) |
| GPT-6.2-Sol | 68.6% (343) | 69.8% (349) | 77.0% (385) | 83.6% (418) | 87.6% (438) | 93.8% (469) | 53.6% (268) |
| GPT-6-Luna | 65.6% (328) | 64.2% (321) | 70.8% (354) | 71.6% (358) | 67.4% (337) | 74.6% (373) | 45.8% (229) |
| DeepSeek V4.1 Flash 1214 | 66.4% (332) | 67.0% (335) | 75.2% (376) | 79.6% (398) | 90.8% (454) | 89.2% (446) | 49.4% (247) |

Percent of all 500 questions, right answers in brackets. Every question of
this run has an answer in every arm. The full history is the same model's:
Sonnet 5.6 and Opus 5.6 answered with it in this run, through Claude Code; the
other four models' full history is the earlier run's. ¹ The earlier run has
no stored full-history answer for 6 Haiku 5.5 questions; they count as wrong.
² Sonnet 5.6 and Opus 5.6 were not in the earlier run: this cell is
**Sonnet 5.5 and Opus 5.5**, a different model. With the full history,
through the Anthropic API, those scored 91.0% and 96.2%, with 6 and 7 answers
missing.

<details>
<summary>The same table for the 448 unseen questions</summary>

| Model | Mem0, 10 memories | Mem0, 30 memories | Keyword search (BM25) | LORE one-shot | LORE multi-turn | Full history | LORE 0.62.50, earlier run |
|---|---:|---:|---:|---:|---:|---:|---:|
| Sonnet 5.6 | 73.9% (331) | 74.8% (335) | 79.5% (356) | 86.2% (386) | 97.8% (438) | 97.1% (435) | 55.4% (248) ² |
| Opus 5.6 | 75.2% (337) | 77.9% (349) | 81.9% (367) | 87.5% (392) | 98.7% (442) | 98.7% (442) | 55.8% (250) ² |
| Haiku 5.5 | 67.0% (300) | 64.5% (289) | 73.0% (327) | 75.2% (337) | 82.4% (369) | 83.0% (372) ¹ | 45.5% (204) |
| GPT-6.2-Sol | 69.4% (311) | 70.1% (314) | 76.8% (344) | 83.3% (373) | 86.8% (389) | 93.3% (418) | 53.3% (239) |
| GPT-6-Luna | 66.5% (298) | 64.7% (290) | 70.3% (315) | 71.0% (318) | 67.9% (304) | 73.7% (330) | 45.8% (205) |
| DeepSeek V4.1 Flash 1214 | 66.7% (299) | 67.4% (302) | 75.2% (337) | 79.7% (357) | 90.4% (405) | 89.5% (401) | 49.6% (222) |

</details>

<details>
<summary>Paired counts, all 500 questions</summary>

| Model | Multi-turn against one-shot | Multi-turn against the full history | One-shot against the full history | One-shot against LORE 0.62.50 | Multi-turn against LORE 0.62.50 |
|---|---|---|---|---|---|
| Sonnet 5.6 ² | 61 / 3, p = 4.7 × 10⁻¹⁵ | 9 / 5, p = 0.42 | 5 / 59, p = 9.0 × 10⁻¹³ | 163 / 8, p = 1.1 × 10⁻³⁸ | 216 / 3, p = 4.2 × 10⁻⁶⁰ |
| Opus 5.6 ² | 57 / 3, p = 6.3 × 10⁻¹⁴ | 3 / 3, p = 1 | 4 / 58, p = 2.6 × 10⁻¹³ | 167 / 8, p = 8.1 × 10⁻⁴⁰ | 214 / 1, p = 8.2 × 10⁻⁶³ |
| Haiku 5.5 | 59 / 23, p = 8.7 × 10⁻⁵ | 44 / 47, p = 0.83 | 31 / 70, p = 0.00013 | 170 / 21, p = 3.6 × 10⁻³⁰ | 198 / 13, p = 1.2 × 10⁻⁴³ |
| GPT-6.2-Sol | 44 / 24, p = 0.021 | 8 / 39, p = 5.5 × 10⁻⁶ | 6 / 57, p = 1.6 × 10⁻¹¹ | 159 / 9, p = 1.3 × 10⁻³⁶ | 189 / 19, p = 2.1 × 10⁻³⁶ |
| GPT-6-Luna | 32 / 53, p = 0.029 | 37 / 73, p = 0.00077 | 42 / 57, p = 0.16 | 153 / 24, p = 3.5 × 10⁻²⁴ | 141 / 33, p = 4.2 × 10⁻¹⁷ |
| DeepSeek V4.1 Flash 1214 | 63 / 7, p = 2.3 × 10⁻¹² | 28 / 20, p = 0.31 | 12 / 60, p = 8.1 × 10⁻⁹ | 159 / 8, p = 1.4 × 10⁻³⁷ | 214 / 7, p = 2.8 × 10⁻⁵⁴ |

Each cell: questions only the first arm got right / questions only the second
got right, and the exact two-sided sign test on those counts. The full
history is the same model's, as in the table above; LORE 0.62.50 is the
earlier run's. ² For Sonnet 5.6 and Opus 5.6 the LORE 0.62.50 columns compare
with **Sonnet 5.5 and Opus 5.5**, a different model, paired by question. The
data file also gives each p corrected by Holm's method over the six models of
a column; at the 0.05 level it changes no conclusion.

The earlier run has no full-history answer for 6 Haiku 5.5 questions; the
full-history columns count them as wrong. Leaving those questions out, Haiku
5.5's multi-turn against the full history is 39 / 47 (p = 0.45) and its
one-shot 26 / 70 (p = 8.1 × 10⁻⁶). Against the earlier run's Sonnet 5.5 and
Opus 5.5 with the full history (a different model, 6 and 7 answers missing,
counted wrong), multi-turn was 40 / 5 and 14 / 1; with the missing questions
left out, 34 / 5 and 7 / 1 (p = 0.07).

</details>

<details>
<summary>Paired counts, 448 unseen questions</summary>

| Model | Multi-turn against one-shot | Multi-turn against the full history | One-shot against the full history | One-shot against LORE 0.62.50 | Multi-turn against LORE 0.62.50 |
|---|---|---|---|---|---|
| Sonnet 5.6 ² | 55 / 3, p = 2.3 × 10⁻¹³ | 8 / 5, p = 0.58 | 5 / 54, p = 1.9 × 10⁻¹¹ | 146 / 8, p = 6.0 × 10⁻³⁴ | 193 / 3, p = 2.5 × 10⁻⁵³ |
| Opus 5.6 ² | 53 / 3, p = 8.1 × 10⁻¹³ | 3 / 3, p = 1 | 4 / 54, p = 3.2 × 10⁻¹² | 150 / 8, p = 4.6 × 10⁻³⁵ | 193 / 1, p = 1.6 × 10⁻⁵⁶ |
| Haiku 5.5 | 53 / 21, p = 0.00026 | 41 / 44, p = 0.83 | 29 / 64, p = 0.00037 | 154 / 21, p = 3.4 × 10⁻²⁶ | 178 / 13, p = 3.3 × 10⁻³⁸ |
| GPT-6.2-Sol | 39 / 23, p = 0.056 | 8 / 37, p = 1.5 × 10⁻⁵ | 6 / 51, p = 5.7 × 10⁻¹⁰ | 143 / 9, p = 3.5 × 10⁻³² | 168 / 18, p = 1.1 × 10⁻³¹ |
| GPT-6-Luna | 31 / 45, p = 0.14 | 34 / 60, p = 0.0095 | 39 / 51, p = 0.25 | 136 / 23, p = 1.0 × 10⁻²⁰ | 129 / 30, p = 7.9 × 10⁻¹⁶ |
| DeepSeek V4.1 Flash 1214 | 55 / 7, p = 2.4 × 10⁻¹⁰ | 24 / 20, p = 0.65 | 11 / 55, p = 3.6 × 10⁻⁸ | 143 / 8, p = 4.1 × 10⁻³³ | 190 / 7, p = 2.1 × 10⁻⁴⁷ |

The missing Haiku 5.5 full-history answers count as wrong here too; leaving
them out, its multi-turn against the full history is 36 / 44 (p = 0.43).

</details>

### Why multi-turn helps

The one-shot model sees a fixed set of beliefs and excerpts. The multi-turn model starts
from the store's `lore snapshot` (2,304 characters on average) and decides
what to read: it searches with its own words, opens a whole session with
`lore session` to read the turns around a hit, and combines several sessions.

- **The gains are largest where one excerpt is not enough:** on
  multi-session questions (Opus 5.6 91 → 118 of 121, DeepSeek 79 → 103) and
  temporal questions (Sonnet 5.6 105 → 125 of 127, DeepSeek 99 → 117), and on
  what the assistant said, where four of the six models answered all 56.
- **The models abstain less.** Sonnet 5.6 said that something was not
  mentioned 69 times one-shot and 35 times multi-turn; Haiku 5.5 149 and 71;
  DeepSeek 105 and 46.
- **Not everything gains.** GPT-6.2-Sol answered 8 fewer knowledge-update
  questions right multi-turn (68 → 60), Haiku 5.5 is still at 14 of 30 on
  preferences, and DeepSeek hit the 10-command cap 21 times.

| Model | Commands per question | Opened a session | Hit the 10-command cap | No command | Abstained, one-shot / multi-turn |
|---|---:|---:|---:|---:|---:|
| Sonnet 5.6 | 3.0 | 77% | 0 | 0 | 69 / 35 |
| Opus 5.6 | 3.7 | 64% | 2 | 0 | 62 / 30 |
| Haiku 5.5 | 2.5 | 32% | 1 | 0 | 149 / 71 |
| GPT-6.2-Sol | 3.0 | 98% | 0 | 0 | 80 / 51 |
| GPT-6-Luna | 1.1 | 7% | 0 | 37 | 79 / 94 |
| DeepSeek V4.1 Flash 1214 | 3.6 | 48% | 21 | 2 | 105 / 46 |

Means and counts over the 500 multi-turn answers. "Opened a session": the
model ran `lore session` at least once. Abstained: the answer's `abstain`
flag was set; 30 of the 500 questions are abstention questions.

### Why GPT-6-Luna got worse

GPT-6-Luna ran 1.1 commands per question, almost all of them `lore ask` (464
of 538), and opened a session for 7% of the questions; GPT-6.2-Sol ran 3.0 and
opened a session for 98%. For 37 questions Luna ran no command and answered
from the snapshot alone. 23 of them are preference questions, and all 23 were
judged wrong: preference questions fell from 15 of 30 one-shot to 3. Of the 53
questions it got right one-shot and wrong multi-turn, 21 had no command and 27
only one `lore ask`. It abstained 94 times, against 79 one-shot. The
multi-turn arm starts from the snapshot, not from the one-shot evidence, so a
model that does not search sees less than it would one-shot.

### By question type

<details>
<summary>Right answers by question type, one-shot / multi-turn / full history, all 500 questions</summary>

| Question type | Questions | Sonnet 5.6 | Opus 5.6 | Haiku 5.5 | GPT-6.2-Sol | GPT-6-Luna | DeepSeek V4.1 Flash 1214 |
|---|---:|---:|---:|---:|---:|---:|---:|
| single-session-user | 64 | 64 / 64 / 64 | 63 / 64 / 64 | 58 / 61 / 62 | 62 / 63 / 63 | 60 / 57 / 62 | 61 / 61 / 63 |
| single-session-assistant | 56 | 51 / 56 / 56 | 51 / 56 / 56 | 49 / 55 / 54 | 52 / 56 / 56 | 53 / 54 / 56 | 50 / 56 / 56 |
| single-session-preference | 30 | 24 / 29 / 29 | 28 / 30 / 30 | 11 / 14 / 17 | 20 / 24 / 23 | 15 / 3 / 18 | 13 / 21 / 14 |
| multi-session | 121 | 89 / 116 / 114 | 91 / 118 / 119 | 70 / 80 / 91 | 82 / 96 / 108 | 63 / 58 / 71 | 79 / 103 / 100 |
| knowledge-update | 72 | 70 / 71 / 71 | 71 / 72 / 72 | 65 / 67 / 64 | 68 / 60 / 70 | 66 / 59 / 65 | 68 / 69 / 68 |
| temporal-reasoning | 127 | 105 / 125 / 123 | 107 / 124 / 123 | 96 / 107 / 101 | 105 / 112 / 121 | 76 / 83 / 76 | 99 / 117 / 117 |
| abstention | 30 | 29 / 29 / 29 | 29 / 30 / 30 | 29 / 30 / 28 | 29 / 27 / 28 | 25 / 23 / 25 | 28 / 27 / 28 |

Questions whose id ends in `_abs` count only as abstention. The full history
is the same model's, as in the main table. Multi-turn trails it most on
multi-session questions: Haiku 5.5 80 against 91, GPT-6.2-Sol 96 against 108,
GPT-6-Luna 58 against 71. Per-type counts for the 448 unseen questions are in
the data file.

</details>

### Tokens per question

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../assets/benchmark/longmemeval-0.62.53-tokens-dark.svg">
  <img src="../assets/benchmark/longmemeval-0.62.53-tokens.svg" width="900" alt="Bar chart of o200k tokens sent per question. The same for every model: the full history 103,705, keyword search 3,017, Mem0 956 at 30 memories and 468 at 10, LORE one-shot 3,017. Multi-turn: Haiku 5.5 9,724, GPT-6-Luna 10,145, Sonnet 5.6 10,182, Opus 5.6 11,975, GPT-6.2-Sol 17,713, DeepSeek V4.1 Flash 1214 21,231. Against the full history, one-shot sends 97% fewer tokens and multi-turn 80 to 91% fewer.">
</picture>

o200k tokens sent per question, counted the same way for every model (see
[token count](#token-count)): the instructions, the memory or history and the
question; multi-turn adds up every model call. Every arm but multi-turn sends
the same text to every model:

| Text sent | o200k tokens per question | Against the full history |
|---|---:|---:|
| Full history | 103,705 | — |
| Keyword search (BM25) | 3,017 | −97.1% |
| LORE one-shot | 3,017 | −97.1% |
| LORE one-shot without beliefs | 2,812 | −97.3% |
| Mem0, 30 memories | 956 | −99.1% |
| Mem0, 10 memories | 468 | −99.5% |

Multi-turn, per model:

| Model | One-shot | Multi-turn | Full history | Multi-turn ÷ one-shot | Multi-turn ÷ full history | Model calls per question |
|---|---:|---:|---:|---:|---:|---:|
| Sonnet 5.6 | 3,017 | 10,182 | 103,705 | 3.4 × | 9.8% | 3.0 |
| Opus 5.6 | 3,017 | 11,975 | 103,705 | 4.0 × | 11.5% | 2.7 |
| Haiku 5.5 | 3,017 | 9,724 | 103,705 | 3.2 × | 9.4% | 2.6 |
| GPT-6.2-Sol | 3,017 | 17,713 | 103,705 | 5.9 × | 17.1% | 4.0 |
| GPT-6-Luna | 3,017 | 10,145 | 103,705 | 3.4 × | 9.8% | 2.1 |
| DeepSeek V4.1 Flash 1214 | 3,017 | 21,231 | 103,705 | 7.0 × | 20.5% | 3.1 |

- **One-shot sends 97.1% fewer tokens than the full history:** 3,017 against
  103,705 per question. 2,769 of them are LORE's evidence (LORE 0.62.50: 933).
  Keyword search sends the same amount by design; Mem0 sends 956 at 30
  memories and 468 at 10.
- **Multi-turn sends 3.2–7.0 times as many tokens as one-shot,** 9.4–20.5% of
  the full history. Each model call sends the whole conversation again: the
  system text, the snapshot, the question, and every earlier command with its
  output. Models that run more commands or read longer output send more:
  GPT-6.2-Sol made 4.0 model calls per question and opened a session for 98%
  of them; DeepSeek hit the 10-command cap 21 times.
- **Providers bill in their own tokenizer,** and Claude's counts this text as
  about 1.4 to 1.6 times as many tokens. The counts each CLI or API reported,
  which also include the CLIs' own prompts and tool definitions, are in the data
  file (`as_reported`).

## What LORE's parts add

Two more arms on all 500 questions take LORE's one-shot evidence apart. Both
send the same answer prompt; their definitions are in the
[method](#keyword-search-without-beliefs-and-mem0-on-all-500).

- **Keyword search (BM25)** uses no LORE code: the history's messages cut into
  passages of at most 150 words, ranked by plain BM25 against the question,
  and given to the model in rank order up to the same o200k size as LORE
  one-shot's memory for that question.
- **Without beliefs** is LORE one-shot's evidence with its belief lines
  removed; the message hits stay as they are.

| Model | LORE one-shot | Without beliefs | Keyword search (BM25) | One-shot against without beliefs | One-shot against BM25 | BM25 against LORE 0.62.50 | Multi-turn against BM25 |
|---|---:|---:|---:|---|---|---|---|
| Sonnet 5.6 ² | 432 | 431 | 402 | 8 / 7, p = 1 | 45 / 15, p = 0.00013 | 148 / 23, p = 1.5 × 10⁻²³ | 91 / 3, p = 1.4 × 10⁻²³ |
| Opus 5.6 ² | 440 | 440 | 413 | 5 / 5, p = 1 | 38 / 11, p = 0.00014 | 149 / 17, p = 1.6 × 10⁻²⁷ | 83 / 2, p = 1.9 × 10⁻²² |
| Haiku 5.5 | 378 | 381 | 364 | 21 / 24, p = 0.77 | 49 / 35, p = 0.16 | 161 / 26, p = 5.7 × 10⁻²⁵ | 70 / 20, p = 1.1 × 10⁻⁷ |
| GPT-6.2-Sol | 418 | 416 | 385 | 8 / 6, p = 0.79 | 46 / 13, p = 1.9 × 10⁻⁵ | 142 / 25, p = 4.7 × 10⁻²¹ | 77 / 24, p = 1.2 × 10⁻⁷ |
| GPT-6-Luna | 358 | 370 | 354 | 25 / 37, p = 0.16 | 37 / 33, p = 0.72 | 146 / 21, p = 3.1 × 10⁻²⁴ | 41 / 58, p = 0.11 |
| DeepSeek V4.1 Flash 1214 | 398 | 402 | 376 | 9 / 13, p = 0.52 | 40 / 18, p = 0.0054 | 151 / 22, p = 7.4 × 10⁻²⁵ | 87 / 9, p = 3.6 × 10⁻¹⁷ |

Right answers of 500. Each paired cell: questions only the first arm got
right / questions only the second got right, and the exact two-sided sign
test. ² For Sonnet 5.6 and Opus 5.6, LORE 0.62.50 is Sonnet 5.5's and Opus
5.5's, a different model.

- **LORE one-shot beats keyword search of the same size for four models:**
  Sonnet 5.6, Opus 5.6, GPT-6.2-Sol and DeepSeek answer 22–33 more questions
  right (p ≤ 0.0054). For Haiku 5.5 (14 more, p = 0.16) and GPT-6-Luna (4
  more, p = 0.72) the difference is within the noise.
- **Most of the gain from LORE 0.62.50 to 0.62.53 is what keyword search with
  that much text gives already.** For the four models in both runs, keyword
  search answers 117–135 more questions right than LORE 0.62.50's one-shot;
  LORE 0.62.53's one-shot adds 4–33 to that.
- **The beliefs make no measurable difference here.** Without them the models
  answer between 2 fewer and 12 more questions right (p ≥ 0.16), with about
  205 o200k tokens less evidence per question; 441 of the 500 questions had
  belief lines. LORE's review is built for coding sessions; its value there is
  not measured by this benchmark.
- **Multi-turn is where LORE stands out.** Running `lore` itself, five models
  answer 50–88 more questions right than keyword search (p ≤ 1.2 × 10⁻⁷);
  GPT-6-Luna answers 17 fewer (p = 0.11).

<details>
<summary>The same comparisons on the 448 unseen questions</summary>

| Model | LORE one-shot | Without beliefs | Keyword search (BM25) | One-shot against without beliefs | One-shot against BM25 | BM25 against LORE 0.62.50 | Multi-turn against BM25 |
|---|---:|---:|---:|---|---|---|---|
| Sonnet 5.6 ² | 386 | 386 | 356 | 6 / 6, p = 1 | 43 / 13, p = 7.3 × 10⁻⁵ | 131 / 23, p = 1.5 × 10⁻¹⁹ | 85 / 3, p = 7.3 × 10⁻²² |
| Opus 5.6 ² | 392 | 393 | 367 | 4 / 5, p = 1 | 36 / 11, p = 0.00035 | 134 / 17, p = 9.7 × 10⁻²⁴ | 77 / 2, p = 1.0 × 10⁻²⁰ |
| Haiku 5.5 | 337 | 342 | 327 | 18 / 23, p = 0.53 | 42 / 32, p = 0.30 | 146 / 23, p = 4.4 × 10⁻²³ | 61 / 19, p = 2.7 × 10⁻⁶ |
| GPT-6.2-Sol | 373 | 370 | 344 | 8 / 5, p = 0.58 | 42 / 13, p = 0.00011 | 130 / 25, p = 2.6 × 10⁻¹⁸ | 68 / 23, p = 2.5 × 10⁻⁶ |
| GPT-6-Luna | 318 | 327 | 315 | 24 / 33, p = 0.29 | 34 / 31, p = 0.80 | 129 / 19, p = 2.8 × 10⁻²¹ | 40 / 51, p = 0.29 |
| DeepSeek V4.1 Flash 1214 | 357 | 358 | 337 | 9 / 10, p = 1 | 36 / 16, p = 0.0078 | 136 / 21, p = 8.1 × 10⁻²² | 77 / 9, p = 1.3 × 10⁻¹⁴ |

</details>

### Session recall

How often the evidence holds the sessions with the answer, on the 470
questions that have answer sessions (abstention questions left out); no model
is involved. Without beliefs, LORE's message hits are the same as one-shot's.

| Evidence | Any answer session | All answer sessions |
|---|---:|---:|
| LORE 0.62.53 one-shot (and without beliefs) | 462 | 435 |
| Keyword search (BM25) | 459 | 415 |
| LORE 0.62.50 one-shot | 460 | 432 |
| Mem0, 30 memories | 457 | 439 |
| Mem0, 10 memories | 457 | 405 |

LORE one-shot and keyword search reach about the same sessions; LORE more
often reaches all of them. Mem0 at 30 memories reaches all of them most
often, yet answers fewer questions right than either: its memories are short
facts extracted from those sessions, not the messages themselves.

## Against Mem0

[Mem0](https://github.com/mem0ai/mem0) 1.0.11 answered all 500 questions,
from the 10 and from the 30 memories closest to the question. It stored each
history as in the earlier run: without its graph store, with gpt-4.1-mini and
Mem0's default extraction prompt, one session at a time in date order with its
date (setup in the [earlier run](#against-mem0-lore-06250)). The memories do
not depend on the answering model. The charts show Mem0 at 30 memories, the
depth Mem0's own LoCoMo runs use, as on the [LoCoMo](benchmark-locomo.md) and
[LEDGER](benchmark-results.md#ledger) pages; the tables show both depths.

| Model | Mem0, 10 | Mem0, 30 | 30 against 10 | One-shot against Mem0 10 | One-shot against Mem0 30 | BM25 against Mem0 10 | BM25 against Mem0 30 |
|---|---:|---:|---|---|---|---|---|
| Sonnet 5.6 | 362 | 370 | 20 / 12, p = 0.22 | 111 / 41, p = 1.2 × 10⁻⁸ | 106 / 44, p = 4.4 × 10⁻⁷ | 107 / 67, p = 0.003 | 106 / 74, p = 0.021 |
| Opus 5.6 | 370 | 386 | 19 / 3, p = 0.00086 | 109 / 39, p = 7.5 × 10⁻⁹ | 98 / 44, p = 6.8 × 10⁻⁶ | 104 / 61, p = 0.001 | 97 / 70, p = 0.044 |
| Haiku 5.5 | 332 | 320 | 18 / 30, p = 0.11 | 106 / 60, p = 0.00044 | 117 / 59, p = 1.5 × 10⁻⁵ | 103 / 71, p = 0.019 | 116 / 72, p = 0.0016 |
| GPT-6.2-Sol | 343 | 349 | 14 / 8, p = 0.29 | 113 / 38, p = 7.7 × 10⁻¹⁰ | 114 / 45, p = 4.3 × 10⁻⁸ | 109 / 67, p = 0.0019 | 109 / 73, p = 0.0093 |
| GPT-6-Luna | 328 | 321 | 19 / 26, p = 0.37 | 93 / 63, p = 0.02 | 96 / 59, p = 0.0037 | 93 / 67, p = 0.048 | 100 / 67, p = 0.013 |
| DeepSeek V4.1 Flash 1214 | 332 | 335 | 23 / 20, p = 0.76 | 115 / 49, p = 2.7 × 10⁻⁷ | 115 / 52, p = 1.2 × 10⁻⁶ | 109 / 65, p = 0.0011 | 111 / 70, p = 0.0028 |

Right answers of 500; paired cells as above.

- **LORE one-shot is ahead of Mem0 at both depths for every model:** 30–75
  more right than with 10 memories (p ≤ 0.02) and 37–69 more than with 30
  (p ≤ 0.0037). On the 448 unseen questions GPT-6-Luna's lead over 10
  memories is within the noise (p = 0.11).
- **Keyword search beats Mem0 at both depths for every model** (p ≤ 0.048 on
  all 500). On the 448 unseen questions the lead is outside the noise in 7 of
  the 12 comparisons.
- **30 memories are clearly better than 10 only for Opus 5.6** (19 gained, 3
  lost, p = 0.00086). Sonnet 5.6, GPT-6.2-Sol and DeepSeek gain a little,
  within the noise; Haiku 5.5 and GPT-6-Luna answer 12 and 7 fewer right, not
  significantly (p = 0.11 and 0.37).
- **Multi-turn is 89–120 questions ahead of Mem0 at 30 memories for five
  models** (p < 10⁻¹²); for GPT-6-Luna, 16 more is within the noise
  (p = 0.26).
- **One-shot is a cheap step up from Mem0:** each additional right answer
  over Mem0 at 30 memories costs 14,900–27,900 o200k tokens (GPT-6.2-Sol
  lowest, GPT-6-Luna highest), over 10 memories 17,000–42,500.
- **Mem0's memory is small:** 231 o200k tokens of memories per question at
  10, 679 at 30, against 2,769 for LORE one-shot's evidence. With the
  instructions and the question, 468, 956 and 3,017 tokens are sent.

<details>
<summary>The same comparisons on the 448 unseen questions</summary>

| Model | Mem0, 10 | Mem0, 30 | 30 against 10 | One-shot against Mem0 10 | One-shot against Mem0 30 | BM25 against Mem0 10 | BM25 against Mem0 30 |
|---|---:|---:|---|---|---|---|---|
| Sonnet 5.6 | 331 | 335 | 15 / 11, p = 0.56 | 93 / 38, p = 1.7 × 10⁻⁶ | 92 / 41, p = 1.2 × 10⁻⁵ | 90 / 65, p = 0.054 | 91 / 70, p = 0.11 |
| Opus 5.6 | 337 | 349 | 15 / 3, p = 0.0075 | 92 / 37, p = 1.4 × 10⁻⁶ | 84 / 41, p = 0.00015 | 88 / 58, p = 0.016 | 84 / 66, p = 0.16 |
| Haiku 5.5 | 300 | 289 | 16 / 27, p = 0.13 | 91 / 54, p = 0.0027 | 102 / 54, p = 0.00015 | 91 / 64, p = 0.036 | 104 / 66, p = 0.0044 |
| GPT-6.2-Sol | 311 | 314 | 11 / 8, p = 0.65 | 97 / 35, p = 6.4 × 10⁻⁸ | 100 / 41, p = 7.2 × 10⁻⁷ | 95 / 62, p = 0.01 | 97 / 67, p = 0.023 |
| GPT-6-Luna | 298 | 290 | 17 / 25, p = 0.28 | 79 / 59, p = 0.11 | 84 / 56, p = 0.022 | 79 / 62, p = 0.18 | 88 / 63, p = 0.05 |
| DeepSeek V4.1 Flash 1214 | 299 | 302 | 20 / 17, p = 0.74 | 101 / 43, p = 1.5 × 10⁻⁶ | 102 / 47, p = 7.7 × 10⁻⁶ | 96 / 58, p = 0.0027 | 99 / 64, p = 0.0076 |

</details>

The first publication of this run compared Mem0 on 150 of the questions only,
with 10 memories; LORE one-shot was ahead there for every model too. Those
numbers stay in the data file.

### What one more right answer costs

Of LORE's arms and the full history, one-shot sends the fewest tokens, so
tokens per right answer always favour it. This chart asks what a better score
costs: the o200k tokens an arm adds over one-shot on all 500 questions,
divided by the right answers it gains. (Over Mem0, the step up to one-shot
costs 14,900–42,500 tokens per additional right answer; see
[against Mem0](#against-mem0).)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../assets/benchmark/longmemeval-0.62.53-tradeoff-dark.svg">
  <img src="../assets/benchmark/longmemeval-0.62.53-tradeoff.svg" width="900" alt="Bar chart of extra o200k tokens per additional right answer over one-shot LORE. Multi-turn: 62,000 for Sonnet 5.6 to 367,000 for GPT-6.2-Sol, no gain for GPT-6-Luna. Full history: 932,000 for Sonnet 5.6 and Opus 5.6 to 3,356,000 for GPT-6-Luna.">
</picture>

- **Multi-turn is the better trade for five of the six models:** one more
  right answer costs 62,000–367,000 tokens, against 932,000–1,291,000 with
  the full history, 2.7–15 times as many.
- **GPT-6.2-Sol gains more with the full history** (51 right answers against
  20), at 2.7 times the tokens for each.
- **GPT-6-Luna does best one-shot.** Multi-turn loses 21 right answers, and
  the full history's gain of 15 is within the noise (p = 0.16).

| Model | Tokens per right answer, one-shot | Multi-turn | Full history | Tokens per additional right answer, multi-turn | Full history |
|---|---:|---:|---:|---:|---:|
| Sonnet 5.6 | 3,492 | 10,389 | 106,692 | 62,000 (+58) | 932,000 (+54) |
| Opus 5.6 | 3,428 | 12,120 | 104,964 | 83,000 (+54) | 932,000 (+54) |
| Haiku 5.5 | 3,991 | 11,744 | 124,346 | 93,000 (+36) | 1,291,000 (+39) |
| GPT-6.2-Sol | 3,609 | 20,221 | 110,559 | 367,000 (+20) | 987,000 (+51) |
| GPT-6-Luna | 4,214 | 15,052 | 139,014 | no gain (−21) | 3,356,000 (+15) |
| DeepSeek V4.1 Flash 1214 | 3,790 | 23,382 | 116,261 | 163,000 (+56) | 1,049,000 (+48) |

In brackets: right answers gained over one-shot. The gains carry the noise of
the [paired counts](#results-with-lore-06253), so small gains make unstable
ratios. These are tokens, not prices: providers charge less for tokens read
from cache, which multi-turn uses most.

### Why Mem0's memory is small

Mem0 does its work when a session is stored: gpt-4.1-mini reads the session,
extracts short facts and updates its list. For a question, Mem0 returns the 10
or 30 facts closest to it, each with its date: 23 o200k tokens per fact on
average. Mem0 finds the right sessions about as often as LORE does (see
[session recall](#session-recall)); what it keeps of them is short. LORE's
index keeps the messages themselves. One `lore ask` returns the matching
beliefs and 24 dated message hits, with up to 1,200 characters around the best
8. That is about 30 lines and 2,769 o200k tokens per question, and it carries the
detail of the conversation.

The earlier run's [Mem0 section](#against-mem0-lore-06250) counts memory as
the prompt minus the prompt with no memory, which adds the lines around the
evidence. In that unit, on the first 150 questions, Mem0's memory at 10 is
240 o200k tokens and LORE 0.62.53's one-shot evidence 2,759.

## Method

Data, judge and the seen questions are those of the earlier run
([data and judge](#data-and-judge), [seen questions](#seen-questions)): all
500 questions of `longmemeval_s_cleaned.json`; gpt-4o-2024-08-06 at
temperature 0 with LongMemEval's own prompts, verdicts used as given. Every
question in every arm of this run has a stored answer and a verdict, and every
reply could be read.

### Answers

- **One-shot, Mem0, keyword search and without beliefs** use the earlier
  run's answer prompt (version 2, sha256
  `02c5790c2f3f7e5cc2018d5b7c776df64e9c3c68cdd121c957f68c92b2fc5708`).
- **Multi-turn** uses the system text of the earlier run's self-search
  variant, unchanged (sha256
  `9d49bb71a20ead1977bfc9a2de59848f42cd8e381125c08a01a58917991014ac`). It names
  `lore search`, `lore session` and `lore ask` with their options and the limit
  of 10 commands, and asks for the same JSON answer. The user text has the
  answer prompt's layout, with the store's `lore snapshot` as the memory. After
  10 commands the next is refused and the model answers.
- **Full history** (Sonnet 5.6 and Opus 5.6, added after this run's first
  publication) uses the earlier full-history arm's prompt unchanged: answer
  prompt version 2 with the whole history in date order as the memory, 103,705
  o200k tokens per question on average (see [token count](#token-count)). In the earlier run, Haiku 5.5's full history (as
  Sonnet 5.5's and Opus 5.5's) went through the Anthropic API, without Claude
  Code's context; GPT's through Codex, DeepSeek's through its API.
- **Models and transport, effort low for all.**

| Model | Model id | One-shot, Mem0, keyword search, without beliefs | Multi-turn | Full history |
|---|---|---|---|---|
| Sonnet 5.6, Opus 5.6, Haiku 5.5 | `claude-sonnet-5-6`, `claude-opus-5-6`, `claude-haiku-5-5` | Claude Code CLI, no tools | Claude Code CLI, one Bash tool held to the three commands | Sonnet 5.6, Opus 5.6: Claude Code CLI, no tools; Haiku 5.5: earlier run, Anthropic API |
| GPT-6.2-Sol, GPT-6-Luna | `gpt-6.2-sol`, `gpt-6-luna` | Codex CLI | Codex CLI, the three commands as MCP tools, nothing else | Earlier run, Codex CLI |
| DeepSeek V4.1 Flash 1214 | `deepseek-flash` | DeepSeek API | DeepSeek API, a tool loop with the three commands | Earlier run, DeepSeek API |

- **CLI versions.** Claude Code updated itself from 2.1.357 to 2.1.358 at
  05:05 on 24 December, and Codex from 0.179.0 to 0.180.0 at 16:01. One-shot
  and the first 150 Mem0 answers ran on 2.1.357 and 0.179.0; of each Claude
  model's 500 multi-turn answers, 115–117 ran on 2.1.357 and the rest on
  2.1.358, and all GPT multi-turn answers on 0.179.0. The full history and the
  arms added later (Mem0 on the other 350 questions, Mem0 at 30 memories,
  keyword search, without beliefs) ran on 2.1.358 and 0.180.0.
- **Claude.** An allow-list, a check of each command before it runs and a
  wrapper hold the Bash tool to `lore search`, `lore session` and `lore ask`
  with the options the system text names; the wrapper refuses an 11th command.
- **GPT.** Codex's shell, patching, web search and other optional tools are
  off; the model calls the three lore tools directly over MCP. Codex runs in a
  sandbox in which the dataset and the run's question and answer files are not
  visible.
- **DeepSeek.** A loop over the chat API offers the same three tools and ends
  when the model replies without a tool call. The API returns only the alias;
  its model list named V4.1 Flash 1214 on the day of the run.
- For GPT and DeepSeek the three tools take typed parameters (search words
  and a limit; a session id with grep, context and truncation; a question) and
  run through the same wrapper as Claude's, without a shell.
- **Tool tests.** Each harness was tested on a synthetic store before its
  first scored answer: the three commands ran, other commands and tools were
  refused or absent, and the dataset could not be read.

### Stores and evidence

- **One-shot evidence** is what one `lore ask <question>` of LORE 0.62.53
  returns (tag `v0.62.53`): the matching beliefs, then 24 dated message hits,
  with up to 1,200 characters around the best 8 and 64 tokens for the others.
  The belief lines are those of the earlier run's stores (the change to
  `lore ask` does not touch beliefs); the message hits come from 0.62.53's
  `lore ask` on an index of the question's history. The evidence went unchanged to every model
  and was not cut: 2,769 o200k tokens on average, at most 3,758 (the earlier
  run fitted LORE's evidence to 2,000). On the 152 questions on which the
  earlier run tested the wider `lore ask` (52 seen, 100 unseen), 139 evidence
  texts are identical to that test's; in the other 13, hits with exactly equal
  scores come in another order.
- **Multi-turn stores** were rebuilt with LORE 0.62.53 as in the earlier run:
  each session became a transcript, was indexed with `lore index` and reviewed
  with `lore review --foreground`, one at a time, as LORE's session-end hook
  does. The reviewer ran through Claude Code with the binary's default models:
  Haiku 5.5 reviewed every session (23,804 calls) and Sonnet 5.6 consolidated
  beliefs (4,399 calls). No review failed or was left out. Memory proposals
  stayed pending, so no store has approved memory lines; the stores hold 14.8
  beliefs on average. Each store's path uses a neutral alias, not the question
  id, because `lore` prints the path in its output. Every multi-turn answer
  starts from an unchanged copy of its store.

### Keyword search, without beliefs and Mem0 on all 500

- **Keyword search (BM25).** No LORE code. Every non-empty user and assistant
  message of the history is split at line and sentence ends and packed in
  order into passages of at most 150 words, never across messages (850
  passages per history on average). Okapi BM25 from `rank_bm25` 0.2.2
  (`BM25Okapi`, k1 1.5, b 0.75) ranks them against the question, with
  lower-cased word tokens, no stop words and no stemming. Passages go to the
  model in rank order, as `Session <date>, <role>: <text>`, until they reach
  the o200k size of LORE one-shot's memory block for the same question; the
  last one is cut at a word. Nothing was tuned on results.
- **Without beliefs.** LORE 0.62.53's one-shot evidence with every belief line
  removed; the same message hits in the same order. For the 59 questions whose
  evidence has no belief line the prompt is the one-shot prompt, and the
  one-shot answer is reused.
- **Mem0 on all 500.** The 350 questions without Mem0 were built on 24–25
  December exactly as the first 150 (same Mem0 release and adapter, same
  model, prompt and order) and answered by all six models from the same 10
  memories per question; the first 150 keep their answers. **Mem0 at 30
  memories** uses the 30 closest memories from the same stores, nothing cut;
  the 2,000-token rule of the 10-memory arm would have cut one question
  (3,336 o200k tokens), and the others stay under about 900. For the first 150 questions the 30-memory lists come
  from their stores rebuilt from the recorded requests, which reproduced the
  earlier memories exactly.
- **Decided after results.** The extension of Mem0 to all 500 questions, the
  30-memory arm and both new arms were decided after the earlier results of
  this run were known, including Mem0's on the first 150 questions. Each was
  defined before its first answer and published whichever way it came out.
- **Tests.** The planned comparisons are one-shot against keyword search and
  against without beliefs; the others in the tables are descriptive. All use
  the exact two-sided sign test per model, on all 500 and on the 448 unseen.

### Token count

- **Unit.** Every token number of this run is o200k (OpenAI's `o200k_base`
  tokenizer), counted the same way for every model: the text sent to the model
  per question. One-shot, Mem0, keyword search, without beliefs, the full
  history and no memory: the system text
  and the user text (the memory or history, the date line, the question and
  the one-line reply format), each counted on its own. Multi-turn: the sum over
  every model call of what that call was sent: the system text, the user text
  with the store's snapshot, and from earlier calls the model's visible text,
  its tool calls (arguments as JSON) and LORE's output as the model received
  it. Left out for every model, because they cannot be counted the same way:
  the CLIs' own prompts, tool definitions and hidden reasoning.
- **Changed from the first publication.** One-shot and the full history are
  now 3,017 and 103,705 tokens per question, not 2,995 and 103,683: the same
  texts with the one-line reply format (22 tokens) that every arm sends.
- **Model calls.** Claude: one per assistant message; DeepSeek: one per
  assistant message of its loop. Codex logs no per-call record: a call is a run
  of tool calls started before the earlier ones completed, with any message
  just before them, and the final message is the last call. Three GPT-6-Luna
  calls of a Codex built-in tool count as calls; their small text is not logged
  and is left out. Parallel tool calls in one model call count once.
- **What the model saw.** Every tool result in the logs has the bytes LORE
  printed, except where Claude Code showed an output over about 30 KB as a
  short preview and kept the rest in a file the model could not read: 4
  (Sonnet 5.6), 16 (Opus 5.6) and 18 (Haiku 5.5) multi-turn answers had such
  an output. The count uses the preview, as the model saw it.
- **Checked against the providers' counts.** Per model, a least-squares fit of
  the reported input on the o200k count and the number of model calls:

| Model | Reported ÷ o200k | Reported per model call, not in the count | R² |
|---|---:|---:|---:|
| Sonnet 5.6 | 1.41 | 2,767 | 0.9987 |
| Opus 5.6 | 1.40 | 2,797 | 0.9989 |
| Haiku 5.5 | 1.45 | 2,763 | 0.9991 |
| GPT-6.2-Sol | 1.01 | 2,889 | 1.0000 |
| GPT-6-Luna | 1.01 | 2,815 | 1.0000 |
| DeepSeek V4.1 Flash 1214 | 1.06 | 608 | 0.9998 |

  The ratio is the provider's tokenizer against o200k on this text; the
  per-call part is what the count leaves out (Claude Code's or Codex's own
  prompt and tool definitions, DeepSeek's tool definitions). On the chat text
  of one-shot and the full history, Claude's ratio is 1.55–1.62; the
  multi-turn text is mostly LORE's JSON output. DeepSeek's loop sent its
  reasoning back; counted in, its ratio is 1.05. The largest gaps (up to about
  3,500 tokens in one answer) are calls with hidden reasoning.

### Changes during the run

Eight changes were made after the protocol was written.

1. **Codex tools.** Codex offers GPT-6.x models their tools through a
   code-running tool by default. A model catalog derived from Codex's own
   gives them direct tool calls and leaves out patching, the clock, tool search
   and multi-agent tools; the three lore tools are approved in advance. Set
   before the first multi-turn answer.
2. **Typed tool parameters** for GPT and DeepSeek, instead of one command
   string, after a first answer in which GPT-6-Luna's unquoted question was
   refused. Set before the first scored answer of either; that answer was
   discarded.
3. **DeepSeek tool test** against the API, not only offline, before its first
   scored multi-turn answer.
4. **Command check, Claude harness.** During the run the check was replaced
   by an equivalent pattern that decides at once. It makes the same decision
   on 3,523 of the 3,536 distinct commands logged until then and refuses the
   other 13 at once, as the check intends. The 13 answers in which a command
   had waited on the old check were asked again with the new one; only the new
   answers are scored.
5. **Full history for Sonnet 5.6 and Opus 5.6,** added after this run's first
   publication, with the earlier full-history arm's prompt, through Claude
   Code like their other arms. Every one of the 1,000 answers was stored and
   judged.
6. **Mem0 on all 500 questions,** at 10 memories, so that every arm covers
   the same questions.
7. **Mem0 at 30 memories,** on the same stores.
8. **Keyword search and LORE one-shot without beliefs.** Every answer of
   arms 6–8 was stored and judged: 2,100 new answers with Mem0 at 10
   memories, 3,000 each with Mem0 at 30, keyword search and without beliefs
   (354 of them reused from one-shot, as defined above).

### Hand checks

40 verdicts were read by hand, 20 per arm across the six models, 10 of them
on abstention questions. All 20 one-shot verdicts agree with the reader's
reading; one of them is lenient. 19 of the 20 multi-turn verdicts agree; the
20th is strict and stands under the rubric. The full-history verdicts of
Sonnet 5.6 and Opus 5.6 and the verdicts of the arms added later (Mem0,
keyword search, without beliefs) were not read by hand.

## Earlier run: LORE 0.62.50

Answered on 21–23 December 2026 and published first; its numbers are
unchanged. Seven models answered all 500 questions with one `lore ask` from
LORE 0.62.50, with no memory and with the full history. Mem0 ran on 150 or 49
of the questions, and three LORE variants on Sonnet 5.5. The numbers, and
every verdict by question id, are in
[`benchmark/2026-12-longmemeval.json`](benchmark/2026-12-longmemeval.json).

### Results with LORE 0.62.50

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../assets/benchmark/longmemeval-dark.svg">
  <img src="../assets/benchmark/longmemeval.svg" width="900" alt="Bar chart of accuracy on the 500 LongMemEval_S questions for seven models. With LORE 0.62.50 the models score 45.8 to 56.2%; with the full history 74.6 to 96.2%. DeepSeek V4 Pro was not run on the full history.">
</picture>

- **LORE 0.62.50 scores 45.8–56.2%; the full history scores 74.6–96.2%.**
  Every model with both arms answered more questions right with the full
  history: 169–207 questions only with the full history, 6–25 only with LORE
  (p < 10⁻²⁶ for each model).
- **LORE uses under 1% of the tokens.** Its evidence adds 960 o200k tokens to
  the prompt per question; the full history adds 103,484.
- **No memory scores 5.8–6.4%.** The models then say that nothing was
  mentioned, which is right on the 30 abstention questions and wrong almost
  everywhere else.
- **The 448 questions not seen before the run** give the same results: LORE
  within 0.6 points of its score on all 500, the full history within 1.0. No
  memory scores 1.5–1.8 points lower on them, because 10 of the 52 seen
  questions are abstention questions.

| Model | No memory | LORE 0.62.50 | Full history | LORE, 448 unseen | Full history, 448 unseen |
|---|---:|---:|---:|---:|---:|
| Opus 5.5 | 6.4% (32) | 56.2% (281) | 96.2% (481) ¹ | 55.8% (250) | 96.0% (430) |
| Sonnet 5.5 | 6.4% (32) | 55.4% (277) | 91.0% (455) ¹ | 55.4% (248) | 90.8% (407) |
| Haiku 5.5 | 6.2% (31) | 45.8% (229) | 83.4% (417) ¹ | 45.5% (204) | 83.0% (372) |
| GPT-6.2-Sol | 6.0% (30) | 53.6% (268) | 93.8% (469) | 53.3% (239) | 93.3% (418) |
| GPT-6-Luna | 6.2% (31) | 45.8% (229) | 74.6% (373) | 45.8% (205) | 73.7% (330) |
| DeepSeek V4.1 Flash 1214 | 6.0% (30) | 49.4% (247) | 89.2% (446) | 49.6% (222) | 89.5% (401) |
| DeepSeek V4 Pro 0813 | 5.8% (29) | 48.6% (243) | — | 49.1% (220) | — |

Percent of 500 questions (448 in the last two columns), right answers in
brackets. ¹ No stored answer for 7 (Opus), 6 (Sonnet) and 6 (Haiku) questions:
the model refused, or its reply could not be read after the retries. They count
as wrong. DeepSeek V4 Pro was not run on the full history.

<details>
<summary>Paired counts, LORE against the full history</summary>

| Model | LORE right, full history wrong | Full history right, LORE wrong | p |
|---|---:|---:|---:|
| Opus 5.5 | 7 | 207 | 2.9 × 10⁻⁵² |
| Sonnet 5.5 | 13 | 191 | 9.6 × 10⁻⁴² |
| Haiku 5.5 | 14 | 202 | 7.3 × 10⁻⁴⁴ |
| GPT-6.2-Sol | 6 | 207 | 1.9 × 10⁻⁵³ |
| GPT-6-Luna | 25 | 169 | 1.9 × 10⁻²⁷ |
| DeepSeek V4.1 Flash 1214 | 6 | 205 | 7.1 × 10⁻⁵³ |

Exact two-sided sign test on the questions where the two arms disagree; a
question without an answer counts as wrong.

</details>

#### By question type, LORE 0.62.50

LORE does worst on what the assistant said (12–15 of 56 right) and on
preferences (3–16 of 30). It comes closest to the full history on facts the
user stated (44–50 of 64) and on updated facts (49–57 of 72).

<details>
<summary>Right answers by question type, LORE 0.62.50 / full history, all 500 questions</summary>

| Question type | Questions | Opus 5.5 | Sonnet 5.5 | Haiku 5.5 | GPT-6.2-Sol | GPT-6-Luna | DeepSeek V4.1 Flash 1214 | DeepSeek V4 Pro 0813 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| single-session-user | 64 | 50 / 63 | 49 / 61 | 44 / 62 | 50 / 63 | 48 / 62 | 49 / 63 | 46 |
| single-session-assistant | 56 | 14 / 54 | 13 / 56 | 12 / 54 | 14 / 56 | 15 / 56 | 13 / 56 | 13 |
| single-session-preference | 30 | 16 / 27 | 15 / 23 | 3 / 17 | 10 / 23 | 7 / 18 | 4 / 14 | 4 |
| multi-session | 121 | 48 / 116 | 44 / 103 | 31 / 91 | 38 / 108 | 30 / 71 | 37 / 100 | 33 |
| knowledge-update | 72 | 54 / 72 | 57 / 68 | 49 / 64 | 54 / 70 | 50 / 65 | 54 / 68 | 52 |
| temporal-reasoning | 127 | 72 / 121 | 69 / 116 | 60 / 101 | 72 / 121 | 53 / 76 | 61 / 117 | 65 |
| abstention | 30 | 27 / 28 | 30 / 28 | 30 / 28 | 30 / 28 | 26 / 25 | 29 / 28 | 30 |

Questions whose id ends in `_abs` count only as abstention. With no memory
every model got 29 or 30 of the 30 abstention questions and at most 2 of the
other 470 right. Per-type counts for no memory and for the 448 unseen
questions are in the data file.

</details>

#### Why LORE 0.62.50 misses

These checks read the stores and evidence of the 49 pilot questions
([seen questions](#seen-questions)); stores and evidence are the same for
every model.

- **The session is found; the answer often is not shown.** `lore ask` in 0.62.50
  returns 24 session hits, each a short excerpt around the match. The session
  that holds the answer was among the hits for 47 of 49 questions. For 37, a
  returned excerpt lay inside a turn marked as holding the answer, and the
  excerpt often stopped before the detail the question asks for.
- **Beliefs describe the user, not the conversation.** The reviewer wrote
  19 beliefs per history. Most active ones (59%) describe how the user
  converses. In the stores read by hand, the facts they keep have no dates and
  drop details, and none records what only the assistant said.
- **Memory stayed empty.** No one approved LORE's memory proposals, so the
  evidence held beliefs and session hits only, as in the
  [coding benchmark](benchmark.md#long-histories).

LORE 0.62.52 changed `lore ask` after these findings. See
[variants](#lore-variants-sonnet-55).

### Against Mem0, LORE 0.62.50

[Mem0](https://github.com/mem0ai/mem0) 1.0.11 stored the same histories for
part of the questions only: 150 questions for GPT-6.2-Sol and both DeepSeek
models (the first 150 of the run order: all 52 seen and 98 unseen), and the 49
pilot questions for the Claude models and GPT-6-Luna. The table compares the
arms on those questions only.

| Model | Questions | No memory | LORE 0.62.50 | Mem0 | Full history | LORE right, Mem0 wrong | Mem0 right, LORE wrong | p | p, Holm |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Opus 5.5 | 49 | 7 | 29 | 31 | 48 | 7 | 9 | 0.80 | 0.80 |
| Sonnet 5.5 | 49 | 7 | 26 | 31 | 45 ¹ | 5 | 10 | 0.30 | 0.67 |
| Haiku 5.5 | 49 | 7 | 22 | 28 | 42 | 5 | 11 | 0.21 | 0.67 |
| GPT-6.2-Sol | 150 | 21 | 75 | 98 | 139 | 15 | 38 | 0.0022 | 0.011 |
| GPT-6-Luna | 49 | 7 | 22 | 29 | 41 | 6 | 13 | 0.17 | 0.67 |
| DeepSeek V4.1 Flash 1214 | 150 | 22 | 65 | 94 | 127 | 14 | 43 | 0.00015 | 0.0011 |
| DeepSeek V4 Pro 0813 | 150 | 21 | 65 | 90 | — | 12 | 37 | 0.00047 | 0.0028 |

Right answers. ¹ Two questions without an answer, counted wrong. p: exact
two-sided sign test, LORE against Mem0; Holm's method corrects for the seven
tests.

- **Mem0 scores higher than LORE 0.62.50 for every model.** On the 150
  questions it is right on 23–29 more, outside the noise for all three models
  (Holm-corrected p ≤ 0.011). On the 49 questions it is 2–7 ahead, within the
  noise for all four.
- **Both stay far below the full history.**
- **Mem0 sends fewer tokens:** 238–240 o200k tokens of memory per question,
  against LORE's 965–987 on the same questions.

Setup: Mem0 1.0.11 without its graph store; gpt-4.1-mini (temperature 0)
extracted and updated memories with Mem0's own default prompt;
text-embedding-3-small and a local Qdrant held them. Each session was added
once, in date order, with its date. Each model answered from the 10 memories
closest to the question, each with its date, fitted to the same 2,000-token
budget as LORE. In the 49 pilot histories, Mem0's update reply was not valid
JSON for 32 of about 2,360 sessions (1.4%). Mem0 then stores nothing for that
session and does not retry. This was not counted for the other histories.

### LORE variants, Sonnet 5.5

Three variants ran on Sonnet 5.5 only, on subsets. **They are not LongMemEval
scores.** The first uses the `lore ask` of LORE 0.62.52; the other two use the
same LORE 0.62.50 binary as the full run, on stores rebuilt with every memory
proposal approved.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../assets/benchmark/longmemeval-variants-dark.svg">
  <img src="../assets/benchmark/longmemeval-variants.svg" width="900" alt="Bar chart of right answers out of 100 unseen questions for Sonnet 5.5: no memory 11, LORE 0.62.50 52, LORE 0.62.52's wider lore ask 83, LORE 0.62.50 with the model running lore itself 90, the full history 86 with one question unanswered. o200k tokens sent per question: 222, 1,178, 2,983, 19,669 and 103,840.">
</picture>

| Arm | Right of 100 | o200k tokens per question | Against LORE 0.62.50: gained / lost, p | Against the full history: gained / lost, p |
|---|---:|---:|---|---|
| No memory | 11 | 222 |  |  |
| LORE 0.62.50, one `lore ask` | 52 | 1,178 |  |  |
| LORE 0.62.52, wider `lore ask` | 83 | 2,983 | 35 / 4, p = 3.4 × 10⁻⁷ | 6 / 9, p = 0.61 |
| LORE 0.62.50, the model runs `lore` itself | 90 | 19,669 | 41 / 3, p = 1.6 × 10⁻⁹ | 10 / 6, p = 0.45 |
| Full history | 86 ¹ | 103,840 |  |  |

The first 100 questions of the run order that were not seen before. ¹ One
question without an answer, counted wrong. Tokens: o200k tokens sent per
question, counted as in the [token count](#token-count) of the 0.62.53 run;
for the model running `lore` itself, summed over its model calls. The counts
the API or CLI reported are in the earlier run's data file.

- **A wider `lore ask` (LORE 0.62.52): 83 against 52.** `lore ask` now shows up
  to 1,200 characters around the match for its best 8 message hits and 64
  tokens for the other 16, instead of 16 tokens each, and leaves English filler
  words out of the query. Its evidence grows from 929 to 2,734 o200k tokens. It
  gained 35 questions and lost 4, two of them abstention questions. Against the
  full history it is within the noise (6 gained, 9 lost). The design was chosen
  on the 52 questions seen before; every development answer precedes the first
  of the 100 test answers. The 83 come from a prototype of the change: its hits
  from the index of each history, its beliefs from the full run's evidence. A
  build of the change, with the same code as 0.62.52, returns the same hits for
  96 of the 100 questions; with its hits the other four were answered again,
  and the score stayed 83. On the coding benchmark the change is not
  significant (1,187 questions, 5 gained, 10 lost, p = 0.30).
- **The model runs `lore` itself (LORE 0.62.50): 90.** Sonnet 5.5 got one Bash
  tool that runs only `lore search`, `lore session` and `lore ask`, at most 10 commands, and
  the output of `lore snapshot` as its notes. It ran 2.7 commands per question
  (median 2), read a session with `lore session` for 69 questions, and hit the
  cap twice. It sends 6.6 times the tokens of the wider `lore ask`; against it,
  12 gained and 5 lost (p = 0.14). Its stores are rebuilt ones with every
  memory proposal approved (next item), and its system text differs from the
  answer prompt: it adds the three commands. No hand check of its 100 verdicts
  is recorded.
- **Approving every memory proposal changes nothing measurable (LORE
  0.62.50).** The stores were rebuilt with every memory proposal approved, then
  each question was answered from one `lore ask` with and without the approved
  memory lines.

| Questions | Approved memory in the evidence | Same store, memory lines left out | Gained / lost | p | o200k tokens per question |
|---|---:|---:|---|---:|---|
| 49 pilot questions | 26 | 25 | 1 / 0 | 1 | 1,164 / 1,075 |
| 100 unseen questions | 51 | 52 | 1 / 2 | 1 | 1,274 / 1,119 |

The reviewer proposed 138 memory entries for the 49 histories and 482 for the
100; all were approved. 22 of 49 and 37 of 100 stores still ended with no
memory line. Both arms read the same rebuilt store, so the rebuild does not
enter this comparison.

<details>
<summary>Right answers by question type, 100 unseen questions</summary>

| Question type | Questions | No memory | LORE 0.62.50, one `lore ask` | LORE 0.62.52, wider `lore ask` | LORE 0.62.50, the model runs `lore` itself | Full history |
|---|---:|---:|---:|---:|---:|---:|
| single-session-user | 15 | 0 | 9 | 15 | 15 | 15 |
| single-session-assistant | 15 | 0 | 1 | 12 | 14 | 15 |
| single-session-preference | 15 | 0 | 6 | 10 | 12 | 9 |
| multi-session | 15 | 0 | 8 | 12 | 13 | 13 |
| knowledge-update | 15 | 0 | 10 | 15 | 14 | 13 |
| temporal-reasoning | 14 | 0 | 7 | 10 | 12 | 12 |
| abstention | 11 | 11 | 11 | 9 | 10 | 9 |

</details>

### Method, LORE 0.62.50 run

#### Data and judge

- **Data.** `longmemeval_s_cleaned.json` from the Hugging Face dataset
  `xiaowu0162/longmemeval-cleaned` (MIT), revision
  `98d7416c24c778c2fee6e6f3006e7a073259d48f`, sha256
  `d6f21ea9d60a0d56f34a05b609c79c88a451d2ae03597821ea3d5a9678c3a442`. 500
  questions: 64 single-session-user, 56 single-session-assistant, 30
  single-session-preference, 121 multi-session, 72 knowledge-update, 127
  temporal-reasoning, and 30 abstention questions (ids ending in `_abs`, counted
  only there). Sessions are read in date order.
- **Judge.** gpt-4o-2024-08-06 at temperature 0, with LongMemEval's own
  prompts from `src/evaluation/evaluate_qa.py` at commit `9e0b455f`, unchanged:
  one prompt per question type, and the abstention prompt for `_abs` ids. A
  verdict is right when the judge's reply contains "yes", as that script reads
  it. Verdicts are used as the judge gave them.
- **Lenient grading.** The preference prompt accepts an answer that uses the
  user's information correctly without covering the whole rubric. The temporal
  prompt does not count an off-by-one number of days as wrong.
- **Hand checks.** In the pilot, whose answers are not in these tables, 12
  verdicts were read and all agreed. A scan of its 196 verdicts found two
  questions judged more leniently than a reader would: three "not mentioned" answers to a yes/no question marked right, and
  one answer that named the place but said it was not mentioned. Reversing all
  four changes a pilot count by one. For the wider `lore ask`, the 4 losses and
  18 of the 35 gains were read; no verdict changes the picture. The verdicts of
  the 500-question run were not read by hand.

#### Answers, LORE 0.62.50 run

- **Prompt.** One answer prompt for every arm and model, written for this run
  (version 2, sha256 `02c5790c2f3f7e5cc2018d5b7c776df64e9c3c68cdd121c957f68c92b2fc5708`).
  It gives the memory first (the evidence, the full history in date order, or
  "no memory"), then the line `Today is <the question's date>.`, then the
  question, and asks for a short JSON answer with an `abstain` flag. When the
  flag is set and the text does not say the information is missing, the judge
  reads "This was not mentioned in our past conversations." before the text.
- **Why the date line.** The question dates are in 2023. Claude Code adds its
  own line with today's date (2026) to the model's context. The prompt names
  its date line as the only valid date. The pilot's first answers showed the
  conflict; the prompt was changed before any reported answer.
- **Models and transport, effort low for all.**

| Model | Model id | No memory and full history | LORE and Mem0 |
|---|---|---|---|
| Opus 5.5, Sonnet 5.5, Haiku 5.5 | `claude-opus-5-5`, `claude-sonnet-5-5`, `claude-haiku-5-5` | Anthropic API, Message Batches | Claude Code CLI, no tools |
| GPT-6.2-Sol, GPT-6-Luna | `gpt-6.2-sol`, `gpt-6-luna` | Codex CLI | Codex CLI |
| DeepSeek V4.1 Flash 1214, V4 Pro 0813 | `deepseek-flash`, `deepseek-v4-pro` | DeepSeek API | DeepSeek API |

Within each Claude model, the LORE and Mem0 arms differ from the others in
transport: the CLI adds its context and the date line above. The CLI
versions were not recorded per answer: Claude Code was 2.1.353 on 20 December
and 2.1.354 late on 21 December; the Codex version is not known. The DeepSeek
API returns only the alias, so the versions rest on the dates: every answer was
written on 21–23 December 2026, after DeepSeek V4.1 Flash 1214 was released.

#### Stores and evidence, LORE 0.62.50

- **Stores.** One LORE store per question, from the pinned 0.62.50 binary (tag
  `v0.62.50`). Each session became a transcript, was indexed with `lore index`
  and reviewed with `lore review --foreground`, one session at a time, as
  LORE's session-end hook does. Haiku 5.5 reviewed every session; Sonnet 5.5
  consolidated beliefs when that step ran. The reviewer ran through Claude
  Code, logged in to a Claude subscription for 485 stores and with Anthropic
  API access for 15. Memory proposals stayed pending.
  Note added with the 0.62.53 run: the step that consolidates beliefs used
  Claude Code's `sonnet` model name, which Claude Code 2.1.354 moved to
  Sonnet 5.6 on 21 December. 179 stores were finished before that update and
  321 after it, so the later ones may have consolidated with Sonnet 5.6; the
  served model was not logged in that run.
- **Exceptions.** In the store of `gpt4_d31cdae3` one of 50 sessions has no
  review: the reviewer model refused that conversation in 8 of 8 tries. The
  session is indexed. Two other reviews failed once with `invalid_request` and
  passed on the retry.
- **Evidence.** One `lore ask <question>` per question: matching beliefs and 24
  session hits with their dates, recorded once and given to every model. The
  evidence was fitted to 2,000 o200k tokens, whole items in order. The budget
  never bound: the largest evidence was 1,223 tokens.

#### Seen questions

The 49 pilot questions (7 per question type, seeded) and 3 prompt checks were
answered and read before the full run, with Sonnet 5.5. LORE, the prompt and
the budgets did not change after that. The tables report all 500 questions and
the 448 others.

## Limits

- **Chat, not coding.** LongMemEval tests recall from chats with an assistant.
  LORE is built for coding sessions; its beliefs are about how a user works,
  and on chat they keep the topic and lose the detail. These results say
  nothing about LORE on coding work; see the [coding benchmark](benchmark.md).
- **Multi-turn differs from one-shot in more than the tools.** It reads
  stores rebuilt and reviewed with LORE 0.62.53, starts from the store's
  snapshot instead of the one-shot evidence, and has its own system text. The
  one-shot beliefs come from the earlier run's stores.
- **No difference found is not equality.** Where multi-turn and the full
  history show no significant difference, a difference of a few questions
  could still exist.
- **Full history from two runs.** Sonnet 5.6 and Opus 5.6 answered with the
  full history in this run, through Claude Code; the other four models' full
  history is the earlier run's, and Haiku 5.5's went through the Anthropic API
  without Claude Code's context. Sonnet 5.6 and Opus 5.6 were not run with no
  memory, and their comparisons with LORE 0.62.50 use Sonnet 5.5 and Opus 5.5,
  a different model.
- **The models could tell it was a benchmark.** In the multi-turn arm, LORE's
  output showed the models the name of the project folder, which contained the
  words "lore-bench". They had no access to the dataset.
- **One tokenizer for every token number.** The counts are o200k of the text
  sent. They leave out what cannot be counted the same way for every model,
  which the providers bill too: the CLIs' own prompts and tool definitions
  (about 2,800 tokens per model call for Claude Code and Codex, about 600 for
  DeepSeek's tools) and hidden reasoning.
- **Seen questions.** The wider `lore ask` was designed on the 52 seen
  questions; the 448 unseen questions are the cleaner test.
- **Arms added after results.** Mem0 on all 500 at 10 and 30 memories,
  keyword search and LORE without beliefs were decided after this run's
  earlier results were known. They were defined before their first answers
  and are published whichever way they came out.
- **Mem0 as configured here.** Mem0 1.0.11 with gpt-4.1-mini, without its
  graph store and with the shared answer prompt, not Mem0's own.
- **Lenient judge.** The judge is a model. Its preference and temporal prompts
  are lenient by design, and the pilot found a few verdicts a reader would
  reverse.
- **One run, no seeds.** Each reported answer and store was produced once.
  Sonnet 5.5 answered the 49 pilot LORE prompts twice, unchanged, through the
  same CLI on 20 and 21–23 December: 29 and 26 right.
- **Subsets in the earlier run.** Its variants ran on 49 or 100 questions with
  Sonnet 5.5 only, and its Mem0 arm on 49 or 150 questions. The variants'
  differences of up to 7 points among themselves and to the full history are
  within the noise.
- **Different transports** within each Claude model in the earlier run, and
  missing answers for 19 Claude full-history questions, counted wrong.
