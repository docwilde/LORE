# Benchmark: LongMemEval_S

[LongMemEval](https://arxiv.org/abs/2410.10813) asks questions about a
user's earlier chats with an assistant. In its LongMemEval_S set, each of the
500 questions comes with its own history: 38–62 chat sessions, about 103,000
tokens (o200k). This page reports two runs on all 500 questions.

- **LORE 0.62.53, answered on 24 December 2026.** Six models answered every
  question twice: once from one `lore ask` (one-shot), and once by running
  `lore search`, `lore session` and `lore ask` themselves (multi-turn). Mem0
  answered 150 of the questions. The numbers, and every verdict by question
  id, are in
  [`benchmark/2026-12-longmemeval-0.62.53.json`](benchmark/2026-12-longmemeval-0.62.53.json).
- **LORE 0.62.50, answered on 21–23 December 2026** (the
  [earlier run](#earlier-run-lore-06250)). Seven models answered from one
  `lore ask`, with no memory and with the full history; Mem0 and three LORE
  variants ran on parts of the questions. Its data is in
  [`benchmark/2026-12-longmemeval.json`](benchmark/2026-12-longmemeval.json).

LongMemEval tests recall from chats with an assistant, not coding work. LORE
was built for coding sessions. See the [limits](#limits).

## Results with LORE 0.62.53

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../assets/benchmark/longmemeval-0.62.53-dark.svg">
  <img src="../assets/benchmark/longmemeval-0.62.53.svg" width="900" alt="Bar chart of accuracy on the 500 LongMemEval_S questions for six models with LORE 0.62.53. One-shot: 71.6 to 88.0%. Multi-turn: 67.4 to 98.8%; Opus 5.6 98.8%, Sonnet 5.6 98.0%. The earlier run's full history, for the four models it ran with: Haiku 5.5 83.4%, GPT-6.2-Sol 93.8%, GPT-6-Luna 74.6%, DeepSeek V4.1 Flash 1214 89.2%.">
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
  of the 448 unseen questions. Neither was run with the full history. The
  earlier run's Sonnet 5.5 and Opus 5.5, a different model, scored 91.0% and
  96.2% with it.
- **DeepSeek and Haiku multi-turn are level with their own full history**
  from the earlier run: 454 against 446 right (28 gained, 20 lost, p = 0.31)
  and 414 against 417 (44 and 47, p = 0.83), at 23% and 13% of its input
  tokens. GPT-6.2-Sol and GPT-6-Luna stay below theirs. One-shot is below the
  full history for Haiku, GPT-6.2-Sol and DeepSeek, and within the noise for
  GPT-6-Luna (p = 0.16).
- **The one-shot prompt is 97.1% smaller than the full history:** 2,995 o200k
  tokens against 103,683. Multi-turn sends 2.0–7.9 times the one-shot input,
  because every command resends the conversation. See
  [tokens](#tokens-per-question).
- **The 448 questions not seen before the runs** give the same picture: every
  arm within 0.8 points of its score on all 500.

| Model | One-shot | Multi-turn | One-shot, 448 unseen | Multi-turn, 448 unseen | Earlier: LORE 0.62.50 | Earlier: full history |
|---|---:|---:|---:|---:|---:|---:|
| Sonnet 5.6 | 86.4% (432) | 98.0% (490) | 86.2% (386) | 97.8% (438) | 55.4% (277) ² | 91.0% (455) ¹ ² |
| Opus 5.6 | 88.0% (440) | 98.8% (494) | 87.5% (392) | 98.7% (442) | 56.2% (281) ² | 96.2% (481) ¹ ² |
| Haiku 5.5 | 75.6% (378) | 82.8% (414) | 75.2% (337) | 82.4% (369) | 45.8% (229) | 83.4% (417) ¹ |
| GPT-6.2-Sol | 83.6% (418) | 87.6% (438) | 83.3% (373) | 86.8% (389) | 53.6% (268) | 93.8% (469) |
| GPT-6-Luna | 71.6% (358) | 67.4% (337) | 71.0% (318) | 67.9% (304) | 45.8% (229) | 74.6% (373) |
| DeepSeek V4.1 Flash 1214 | 79.6% (398) | 90.8% (454) | 79.7% (357) | 90.4% (405) | 49.4% (247) | 89.2% (446) |

Percent of 500 questions (448 in the unseen columns), right answers in
brackets. Every question of this run has an answer. ¹ In the earlier run,
no stored answer for 6 (Sonnet 5.5), 7 (Opus 5.5) and 6 (Haiku 5.5)
full-history questions; they count as wrong. ² Sonnet 5.6 and Opus 5.6 were
not in the earlier run: these cells are **Sonnet 5.5 and Opus 5.5**, a
different model.

<details>
<summary>Paired counts, all 500 questions</summary>

| Model | Multi-turn against one-shot | One-shot against LORE 0.62.50 | Multi-turn against LORE 0.62.50 | One-shot against the full history | Multi-turn against the full history |
|---|---|---|---|---|---|
| Sonnet 5.6 ² | 61 / 3, p = 4.7 × 10⁻¹⁵ | 163 / 8, p = 1.1 × 10⁻³⁸ | 216 / 3, p = 4.2 × 10⁻⁶⁰ | 24 / 47, p = 0.0086 | 40 / 5, p = 7.9 × 10⁻⁸ |
| Opus 5.6 ² | 57 / 3, p = 6.2 × 10⁻¹⁴ | 167 / 8, p = 8.1 × 10⁻⁴⁰ | 214 / 1, p = 8.2 × 10⁻⁶³ | 12 / 53, p = 2.8 × 10⁻⁷ | 14 / 1, p = 0.00098 |
| Haiku 5.5 | 59 / 23, p = 8.7 × 10⁻⁵ | 170 / 21, p = 3.6 × 10⁻³⁰ | 198 / 13, p = 1.2 × 10⁻⁴³ | 31 / 70, p = 0.00013 | 44 / 47, p = 0.83 |
| GPT-6.2-Sol | 44 / 24, p = 0.021 | 159 / 9, p = 1.3 × 10⁻³⁶ | 189 / 19, p = 2.1 × 10⁻³⁶ | 6 / 57, p = 1.6 × 10⁻¹¹ | 8 / 39, p = 5.5 × 10⁻⁶ |
| GPT-6-Luna | 32 / 53, p = 0.029 | 153 / 24, p = 3.5 × 10⁻²⁴ | 141 / 33, p = 4.2 × 10⁻¹⁷ | 42 / 57, p = 0.16 | 37 / 73, p = 0.00077 |
| DeepSeek V4.1 Flash 1214 | 63 / 7, p = 2.3 × 10⁻¹² | 159 / 8, p = 1.4 × 10⁻³⁷ | 214 / 7, p = 2.9 × 10⁻⁵⁴ | 12 / 60, p = 8.1 × 10⁻⁹ | 28 / 20, p = 0.31 |

Each cell: questions only the first arm got right / questions only the second
got right, and the exact two-sided sign test on those counts. LORE 0.62.50 and
the full history are the earlier run's answers by the same model. ² For
Sonnet 5.6 and Opus 5.6 the last three columns compare with **Sonnet 5.5 and
Opus 5.5**, a different model, paired by question. The data file also gives
each p corrected by Holm's method over the six models of a column; at the
0.05 level it changes no conclusion.

The earlier run has no full-history answer for 6 (Sonnet 5.5), 7 (Opus 5.5)
and 6 (Haiku 5.5) questions; the last two columns count them as wrong.
Leaving those questions out, multi-turn against the full history is 34 / 5
(p = 2.4 × 10⁻⁶) for Sonnet 5.6, **7 / 1 (p = 0.07) for Opus 5.6** and
39 / 47 (p = 0.45) for Haiku 5.5; one-shot against it is 19 / 47, 6 / 53 and
26 / 70 (p < 0.001 for each).

</details>

<details>
<summary>Paired counts, 448 unseen questions</summary>

| Model | Multi-turn against one-shot | One-shot against LORE 0.62.50 | Multi-turn against LORE 0.62.50 | One-shot against the full history | Multi-turn against the full history |
|---|---|---|---|---|---|
| Sonnet 5.6 ² | 55 / 3, p = 2.3 × 10⁻¹³ | 146 / 8, p = 6.0 × 10⁻³⁴ | 193 / 3, p = 2.5 × 10⁻⁵³ | 22 / 43, p = 0.013 | 36 / 5, p = 7.8 × 10⁻⁷ |
| Opus 5.6 ² | 53 / 3, p = 8.1 × 10⁻¹³ | 150 / 8, p = 4.6 × 10⁻³⁵ | 193 / 1, p = 1.5 × 10⁻⁵⁶ | 11 / 49, p = 7.6 × 10⁻⁷ | 13 / 1, p = 0.0018 |
| Haiku 5.5 | 53 / 21, p = 0.00026 | 154 / 21, p = 3.4 × 10⁻²⁶ | 178 / 13, p = 3.3 × 10⁻³⁸ | 29 / 64, p = 0.00037 | 41 / 44, p = 0.83 |
| GPT-6.2-Sol | 39 / 23, p = 0.056 | 143 / 9, p = 3.5 × 10⁻³² | 168 / 18, p = 1.1 × 10⁻³¹ | 6 / 51, p = 5.7 × 10⁻¹⁰ | 8 / 37, p = 1.5 × 10⁻⁵ |
| GPT-6-Luna | 31 / 45, p = 0.14 | 136 / 23, p = 1.0 × 10⁻²⁰ | 129 / 30, p = 7.9 × 10⁻¹⁶ | 39 / 51, p = 0.25 | 34 / 60, p = 0.0095 |
| DeepSeek V4.1 Flash 1214 | 55 / 7, p = 2.4 × 10⁻¹⁰ | 143 / 8, p = 4.1 × 10⁻³³ | 190 / 7, p = 2.1 × 10⁻⁴⁷ | 11 / 55, p = 3.6 × 10⁻⁸ | 24 / 20, p = 0.65 |

Missing full-history answers count as wrong here too. Leaving them out,
multi-turn against the full history is 32 / 5 for Sonnet 5.6, 6 / 1
(p = 0.12) for Opus 5.6 and 36 / 44 (p = 0.43) for Haiku 5.5.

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
<summary>Right answers by question type, one-shot / multi-turn, all 500 questions</summary>

| Question type | Questions | Sonnet 5.6 | Opus 5.6 | Haiku 5.5 | GPT-6.2-Sol | GPT-6-Luna | DeepSeek V4.1 Flash 1214 |
|---|---:|---:|---:|---:|---:|---:|---:|
| single-session-user | 64 | 64 / 64 | 63 / 64 | 58 / 61 | 62 / 63 | 60 / 57 | 61 / 61 |
| single-session-assistant | 56 | 51 / 56 | 51 / 56 | 49 / 55 | 52 / 56 | 53 / 54 | 50 / 56 |
| single-session-preference | 30 | 24 / 29 | 28 / 30 | 11 / 14 | 20 / 24 | 15 / 3 | 13 / 21 |
| multi-session | 121 | 89 / 116 | 91 / 118 | 70 / 80 | 82 / 96 | 63 / 58 | 79 / 103 |
| knowledge-update | 72 | 70 / 71 | 71 / 72 | 65 / 67 | 68 / 60 | 66 / 59 | 68 / 69 |
| temporal-reasoning | 127 | 105 / 125 | 107 / 124 | 96 / 107 | 105 / 112 | 76 / 83 | 99 / 117 |
| abstention | 30 | 29 / 29 | 29 / 30 | 29 / 30 | 29 / 27 | 25 / 23 | 28 / 27 |

Questions whose id ends in `_abs` count only as abstention. Per-type counts
for the 448 unseen questions are in the data file.

</details>

### Tokens per question

| Model | One-shot | Multi-turn | Multi-turn ÷ one-shot | Read from cache, multi-turn | Full history, earlier run | Multi-turn ÷ full history |
|---|---:|---:|---:|---:|---:|---:|
| Sonnet 5.6 | 5,206 | 22,528 | 4.3 × | 61% | — | — |
| Opus 5.6 | 5,202 | 24,183 | 4.6 × | 51% | — | — |
| Haiku 5.5 | 5,227 | 21,293 | 4.1 × | 55% | 167,775 | 13% |
| GPT-6.2-Sol | 8,268 | 29,266 | 3.5 × | 75% | 108,989 | 27% |
| GPT-6-Luna | 8,126 | 16,127 | 2.0 × | 35% | 108,847 | 15% |
| DeepSeek V4.1 Flash 1214 | 3,093 | 24,300 | 7.9 × | 58% | 104,926 | 23% |

Mean input tokens per question as each interface reported them, cache reads
included. Claude Code and Codex count their own fixed prompt; the DeepSeek
API counts the request alone. Multi-turn sums every round. The full history is
the earlier run's, by the same model; for Haiku 5.5 it went through the
Anthropic API, not Claude Code. Sonnet 5.6 and Opus 5.6 were not run with it.

- **One-shot:** the prompt is 2,995 o200k tokens on average, of which 2,769
  are LORE's evidence (LORE 0.62.50: 933). The full history's prompt is
  103,683, so the one-shot prompt is 97.1% smaller.
- **Multi-turn sends 2.0–7.9 times the one-shot input** (4.1–4.6 times for
  the Claude models). Each command starts a new round, and each round sends
  the whole conversation again: the system text, the snapshot, the question,
  and every earlier command with its output. The providers read 35–75% of it
  from their cache. DeepSeek's ratio is the largest because its one-shot count
  carries no CLI prompt.
- **Output** grows too: 132 to 386 tokens per question for Sonnet 5.6, 138 to
  505 for DeepSeek; all per model in the data file.

## Against Mem0

[Mem0](https://github.com/mem0ai/mem0) answered the same 150 questions as in
the earlier run: the first 150 of the run order, 52 seen and 98 unseen. Its
memories are the earlier run's, unchanged: Mem0 1.0.11 without its graph
store, with gpt-4.1-mini and Mem0's default extraction prompt (setup in the
[earlier run](#against-mem0-lore-06250)). The memories retrieved for a
question do not depend on the answering model. Sonnet 5.6, Opus 5.6, Haiku 5.5
and GPT-6-Luna answered from them on 24 December 2026; the GPT-6.2-Sol and
DeepSeek answers are the earlier run's, by the same model with the same
prompt and memories. As in the earlier run, the memories were fitted to 2,000
o200k tokens; the fit never cut one. Input per question, as each interface
reported it: 1,264–1,289 tokens for the Claude models, 5,570 for GPT-6-Luna,
5,712 for GPT-6.2-Sol and 498 for DeepSeek.

| Model | Mem0 | LORE one-shot | Mem0 right, one-shot wrong / the reverse | p | p, Holm | LORE multi-turn | Mem0 right, multi-turn wrong / the reverse | p | p, Holm |
|---|---:|---:|---|---:|---:|---:|---|---:|---:|
| Sonnet 5.6 | 104 | 129 | 10 / 35 | 0.00025 | 0.00099 | 147 | 0 / 43 | 2.3 × 10⁻¹³ | 1.4 × 10⁻¹² |
| Opus 5.6 | 106 | 136 | 6 / 36 | 2.8 × 10⁻⁶ | 1.7 × 10⁻⁵ | 149 | 0 / 43 | 2.3 × 10⁻¹³ | 1.4 × 10⁻¹² |
| Haiku 5.5 | 99 | 108 | 22 / 31 | 0.27 | 0.29 | 124 | 10 / 35 | 0.00025 | 0.00049 |
| GPT-6.2-Sol ³ | 98 | 127 | 9 / 38 | 2.5 × 10⁻⁵ | 0.00012 | 131 | 6 / 39 | 5.4 × 10⁻⁷ | 1.6 × 10⁻⁶ |
| GPT-6-Luna | 98 | 109 | 18 / 29 | 0.14 | 0.29 | 97 | 31 / 30 | 1 | 1 |
| DeepSeek V4.1 Flash 1214 ³ | 94 | 115 | 15 / 36 | 0.0046 | 0.014 | 132 | 7 / 45 | 7.0 × 10⁻⁸ | 2.8 × 10⁻⁷ |

Right answers of 150. p: exact two-sided sign test; Holm's method corrects
over the six models of each comparison. ³ Mem0 answers from the earlier run.

- **One-shot LORE 0.62.53 answers more questions right than Mem0 for every
  model,** by 9–30 of 150. The lead is outside the noise for Sonnet 5.6,
  Opus 5.6, GPT-6.2-Sol and DeepSeek (Holm-corrected p ≤ 0.014) and within it
  for Haiku 5.5 and GPT-6-Luna.
- **On the 98 unseen questions,** which played no part in designing the wider
  `lore ask`, the one-shot lead is 0–16 and outside the noise (p < 0.05,
  uncorrected) for Opus 5.6, GPT-6.2-Sol and DeepSeek only.
- **Multi-turn is 25–43 questions ahead of Mem0 for five models**
  (Holm-corrected p ≤ 0.0005). GPT-6-Luna multi-turn is level with Mem0: 97
  against 98.
- **Mem0's memory is a twelfth of LORE's evidence:** 223 o200k tokens per
  question against 2,731 for one-shot LORE on the same questions.

<details>
<summary>Mem0 against LORE 0.62.53, 98 unseen questions</summary>

| Model | Mem0 | LORE one-shot | Mem0 right, one-shot wrong / the reverse | p | LORE multi-turn | Mem0 right, multi-turn wrong / the reverse | p |
|---|---:|---:|---|---:|---:|---|---:|
| Sonnet 5.6 | 73 | 83 | 7 / 17 | 0.064 | 95 | 0 / 22 | 4.8 × 10⁻⁷ |
| Opus 5.6 | 73 | 88 | 4 / 19 | 0.0026 | 97 | 0 / 24 | 1.2 × 10⁻⁷ |
| Haiku 5.5 | 67 | 67 | 16 / 16 | 1 | 79 | 7 / 19 | 0.029 |
| GPT-6.2-Sol ³ | 66 | 82 | 6 / 22 | 0.0037 | 82 | 5 / 21 | 0.0025 |
| GPT-6-Luna | 68 | 69 | 14 / 15 | 1 | 64 | 22 / 18 | 0.64 |
| DeepSeek V4.1 Flash 1214 ³ | 61 | 74 | 9 / 22 | 0.029 | 83 | 6 / 28 | 0.00019 |

</details>

### Why Mem0's memory is small

Mem0 does its work when a session is stored: gpt-4.1-mini reads the session,
extracts short facts and updates its list. For a question, Mem0 returns the 10
facts closest to it, each with its date: 22 tokens per fact on average. LORE's
index keeps the messages themselves. One `lore ask` returns the matching
beliefs and 24 dated message hits, with up to 1,200 characters around the best
8. That is about 30 lines and 2,769 tokens per question, and it carries the
detail of the conversation.

The earlier run's [Mem0 section](#against-mem0-lore-06250) counts memory as
the prompt minus the prompt with no memory, which adds the lines around the
evidence. In that unit Mem0's memory on these 150 questions is 240 tokens and
LORE 0.62.53's one-shot evidence 2,759.

## Method

Data, judge and the seen questions are those of the earlier run
([data and judge](#data-and-judge), [seen questions](#seen-questions)): all
500 questions of `longmemeval_s_cleaned.json`; gpt-4o-2024-08-06 at
temperature 0 with LongMemEval's own prompts, verdicts used as given. Every
question in every arm of this run has a stored answer and a verdict, and every
reply could be read.

### Answers

- **One-shot and Mem0** use the earlier run's answer prompt (version 2,
  sha256 `02c5790c2f3f7e5cc2018d5b7c776df64e9c3c68cdd121c957f68c92b2fc5708`).
- **Multi-turn** uses the system text of the earlier run's self-search
  variant, unchanged (sha256
  `9d49bb71a20ead1977bfc9a2de59848f42cd8e381125c08a01a58917991014ac`). It names
  `lore search`, `lore session` and `lore ask` with their options and the limit
  of 10 commands, and asks for the same JSON answer. The user text has the
  answer prompt's layout, with the store's `lore snapshot` as the memory. After
  10 commands the next is refused and the model answers.
- **Models and transport, effort low for all.**

| Model | Model id | One-shot and Mem0 | Multi-turn |
|---|---|---|---|
| Sonnet 5.6, Opus 5.6, Haiku 5.5 | `claude-sonnet-5-6`, `claude-opus-5-6`, `claude-haiku-5-5` | Claude Code CLI 2.1.357, no tools | Claude Code CLI 2.1.357, one Bash tool held to the three commands |
| GPT-6.2-Sol, GPT-6-Luna | `gpt-6.2-sol`, `gpt-6-luna` | Codex CLI 0.179.0 | Codex CLI 0.179.0, the three commands as MCP tools, nothing else |
| DeepSeek V4.1 Flash 1214 | `deepseek-flash` | DeepSeek API | DeepSeek API, a tool loop with the three commands |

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

### Changes during the run

Four changes were made after the protocol was written.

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

### Hand checks

40 verdicts were read by hand, 20 per arm across the six models, 10 of them
on abstention questions. All 20 one-shot verdicts agree with the reader's
reading; one of them is lenient. 19 of the 20 multi-turn verdicts agree; the
20th is strict and stands under the rubric.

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
  <img src="../assets/benchmark/longmemeval-variants.svg" width="900" alt="Bar chart of right answers out of 100 unseen questions for Sonnet 5.5: no memory 11, LORE 0.62.50 52, LORE 0.62.52's wider lore ask 83, LORE 0.62.50 with the model running lore itself 90, the full history 86 with one question unanswered. Input tokens per question: 317, 2,291, 5,153, 38,681 and 168,222.">
</picture>

| Arm | Right of 100 | Input tokens per question | Against LORE 0.62.50: gained / lost, p | Against the full history: gained / lost, p |
|---|---:|---:|---|---|
| No memory | 11 | 317 |  |  |
| LORE 0.62.50, one `lore ask` | 52 | 2,291 |  |  |
| LORE 0.62.52, wider `lore ask` | 83 | 5,153 | 35 / 4, p = 3.4 × 10⁻⁷ | 6 / 9, p = 0.61 |
| LORE 0.62.50, the model runs `lore` itself | 90 | 38,681 | 41 / 3, p = 1.6 × 10⁻⁹ | 10 / 6, p = 0.45 |
| Full history | 86 ¹ | 168,222 |  |  |

The first 100 questions of the run order that were not seen before. ¹ One
question without an answer, counted wrong. Input tokens: the mean the API or
CLI reported per answer. No memory and the full history went through the
Anthropic API; the LORE arms through Claude Code, whose count includes its own
fixed prompt. For the model running `lore` itself, the count is summed over its
turns and includes cache reads.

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
  cap twice. It uses 7.5 times the tokens of the wider `lore ask`; against it,
  12 gained and 5 lost (p = 0.14). Its stores are rebuilt ones with every
  memory proposal approved (next item), and its system text differs from the
  answer prompt: it adds the three commands. No hand check of its 100 verdicts
  is recorded.
- **Approving every memory proposal changes nothing measurable (LORE
  0.62.50).** The stores were rebuilt with every memory proposal approved, then
  each question was answered from one `lore ask` with and without the approved
  memory lines.

| Questions | Approved memory in the evidence | Same store, memory lines left out | Gained / lost | p | Input tokens per question |
|---|---:|---:|---|---:|---|
| 49 pilot questions | 26 | 25 | 1 / 0 | 1 | 2,271 / 2,127 |
| 100 unseen questions | 51 | 52 | 1 / 2 | 1 | 2,450 / 2,198 |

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
- **Models across runs.** Sonnet 5.6 and Opus 5.6 were not run with the full
  history or with no memory; their comparisons with the earlier run use
  Sonnet 5.5 and Opus 5.5, a different model. The full history was not run
  again: every full-history number is the earlier run's.
- **Tokens as each interface counts them.** Claude Code and Codex include
  their own fixed prompt and the models' tokenizers differ, so input counts
  compare across arms of one model, not across models. Only the o200k counts
  are the same unit for every model.
- **Seen questions.** The wider `lore ask` was designed on the 52 seen
  questions, and the 150 Mem0 questions include them; the 448 and 98 unseen
  questions are the cleaner test.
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
