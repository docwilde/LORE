# Benchmark: LongMemEval_S

[LongMemEval](https://arxiv.org/abs/2410.10813) asks questions about a
user's earlier chats with an assistant. In its LongMemEval_S set, each of the
500 questions comes with its own history: 38–62 chat sessions, about 103,000
tokens (o200k). This page reports LORE 0.62.50 on all 500 questions with seven
models, against no memory and the full history. It also reports Mem0 on part
of the questions, and three LORE variants on Sonnet 5.5. The numbers, and
every verdict by question id, are in
[`benchmark/2026-12-longmemeval.json`](benchmark/2026-12-longmemeval.json).

LongMemEval tests recall from chats with an assistant, not coding work. LORE
was built for coding sessions. See the [limits](#limits).

## Results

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

### By question type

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

### Why LORE misses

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

## Against Mem0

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

## LORE variants, Sonnet 5.5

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

## Method

### Data and judge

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

### Answers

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

### LORE

- **Stores.** One LORE store per question, from the pinned 0.62.50 binary (tag
  `v0.62.50`). Each session became a transcript, was indexed with `lore index`
  and reviewed with `lore review --foreground`, one session at a time, as
  LORE's session-end hook does. Haiku 5.5 reviewed every session; Sonnet 5.5
  consolidated beliefs when that step ran. The reviewer ran through Claude
  Code, logged in to a Claude subscription for 485 stores and with Anthropic
  API access for 15. Memory proposals stayed pending.
- **Exceptions.** In the store of `gpt4_d31cdae3` one of 50 sessions has no
  review: the reviewer model refused that conversation in 8 of 8 tries. The
  session is indexed. Two other reviews failed once with `invalid_request` and
  passed on the retry.
- **Evidence.** One `lore ask <question>` per question: matching beliefs and 24
  session hits with their dates, recorded once and given to every model. The
  evidence was fitted to 2,000 o200k tokens, whole items in order. The budget
  never bound: the largest evidence was 1,223 tokens.

### Seen questions

The 49 pilot questions (7 per question type, seeded) and 3 prompt checks were
answered and read before the full run, with Sonnet 5.5. LORE, the prompt and
the budgets did not change after that. The tables report all 500 questions and
the 448 others.

## Limits

- **Chat, not coding.** LongMemEval tests recall from chats with an assistant.
  LORE is built for coding sessions; its beliefs are about how a user works,
  and on chat they keep the topic and lose the detail. These results say
  nothing about LORE on coding work; see the [coding benchmark](benchmark.md).
- **One-shot evidence against an agent.** The 500-question run gives the model
  one `lore ask` result. A coding agent with LORE can search further, as the
  self-search variant does; that variant ran on 100 questions with one model.
- **Lenient judge.** The judge is a model. Its preference and temporal prompts
  are lenient by design, and the pilot found a few verdicts a reader would
  reverse.
- **One run, no seeds.** Each reported answer and store was produced once.
  Sonnet 5.5 answered the 49 pilot LORE prompts twice, unchanged, through the
  same CLI on 20 and 21–23 December: 29 and 26 right.
- **Subsets for the variants and Mem0.** The variants ran on 49 or 100
  questions with Sonnet 5.5 only; Mem0 on 49 or 150 questions. The variants'
  differences of up to 7 points among themselves and to the full history are
  within the noise.
- **Different transports** within each Claude model, and missing answers for
  19 Claude full-history questions, counted wrong.
