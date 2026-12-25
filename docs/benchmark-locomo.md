# Benchmark: LoCoMo

[LoCoMo](https://arxiv.org/abs/2402.17753) (Maharana et al., ACL 2024) asks
questions about very long conversations between two people: each of its 10
conversations runs over 19–32 sessions spread across months. This page
reports a run on **all 10 conversations, 1,540 questions**: every question of
categories 1–4 (multi-hop, temporal, open-domain, single-hop), without the
adversarial category 5.

Six models answered every question five ways, on 24 and 25 December 2026,
with LORE 0.62.53: from one `lore ask` (one-shot), by running `lore search`,
`lore session` and `lore ask` themselves (multi-turn), with the full
conversation (full history), and with Mem0 1.0.11 at 10 and at 30 memories
per speaker. The numbers, and every verdict by question id, are in
[`benchmark/2026-12-locomo.json`](benchmark/2026-12-locomo.json).

LoCoMo is published under CC BY-NC 4.0; this page and the data file reproduce
no text from it. See the [limits](#limits).

## Results

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../assets/benchmark/locomo-0.62.53-dark.svg">
  <img src="../assets/benchmark/locomo-0.62.53.svg" width="900" alt="Bar chart of accuracy on LoCoMo's 10 conversations, 1,540 questions, for six models: Mem0 at 30 memories per speaker 54.9 to 72.1%, LORE 0.62.53 one-shot 64.4 to 76.6%, multi-turn 81.2 to 96.0%, full history 70.4 to 95.3%.">
</picture>

- **Multi-turn LORE scores 81.2–96.0%** and is above one-shot for every model,
  by 15.6–19.9 points (a net 240–307 more questions right), in each of the 10
  conversations. Opus 5.6 reaches 96.0% and Sonnet 5.6 93.4%.
- **Multi-turn against the full history:** for five models the two are within
  1.2 points of each other, multi-turn ahead for four of them and the full
  history for GPT-6.2-Sol. No sign test finds a significant difference
  (question level p = 0.11–0.60), which is not proof that the two are equal;
  for Opus 5.6 the interval over conversations lies just above zero. For
  Haiku 5.5, multi-turn is clearly ahead (81.2% against 70.4%, and in all 10
  conversations). Multi-turn sends 36–79% of the full history's tokens.
- **One-shot LORE scores 64.4–76.6%** with 1,309 o200k tokens per question,
  6% of the full history's 20,533. It stays below the full history for every
  model: by 6.0 points for Haiku 5.5, by 15.0–18.8 points for the others.
- **Mem0 at 30 memories per speaker**, the depth Mem0's own LoCoMo
  evaluation uses, scores 54.9–72.1%: 4.9–10.1 points better than at 10
  (49.1–62.1%), for every model. **LORE one-shot is 4.5–11.4 points ahead of
  it**, with fewer tokens (1,309 against 1,898 per question). The lead is
  smallest for Opus 5.6 (4.5 points) and Sonnet 5.6 (5.2 points), where Mem0
  is ahead in 2 and 3 of the 10 conversations. On multi-hop questions Mem0 at
  30 is slightly ahead on average.
- **LORE's review kept almost nothing from these conversations:** one belief
  for one conversation, none for the other nine. LORE's session-end review
  keeps what a coding assistant should remember; a chat between two friends
  gives it little. These results measure LORE's session search.

The first two conversations (233 questions) were published on their own on 24
December. On those two, one-shot was 10.7–18.5 points ahead of Mem0 at 30
memories per speaker; on all 10 the lead is 4.5–11.4 points.

| Model | Mem0, 10 per speaker | Mem0, 30 per speaker | LORE one-shot | LORE multi-turn | Full history |
|---|---:|---:|---:|---:|---:|
| Opus 5.6 | 62.1% (956) | 72.1% (1111) | 76.6% (1180) | 96.0% (1478) | 95.3% (1468) |
| Sonnet 5.6 | 60.5% (931) | 69.3% (1067) | 74.5% (1147) | 93.4% (1439) | 92.7% (1427) |
| DeepSeek V4.1 Flash 1214 | 49.3% (759) | 56.6% (872) | 68.0% (1047) | 87.9% (1354) | 86.8% (1336) |
| GPT-6.2-Sol | 54.4% (837) | 62.7% (965) | 71.2% (1097) | 87.3% (1345) | 88.3% (1360) |
| GPT-6-Luna | 51.9% (800) | 56.8% (875) | 67.1% (1033) | 82.7% (1273) | 82.1% (1264) |
| Haiku 5.5 | 49.1% (756) | 54.9% (846) | 64.4% (991) | 81.2% (1251) | 70.4% (1084) |

Percent of 1,540 questions, right answers in brackets; sorted by multi-turn.
Every question has an answer in every arm. The judge is gpt-4o-2024-08-06
with the LLM-judge prompt Mem0 published for LoCoMo (see [method](#method)).

### Paired comparisons

Questions only the first arm got right / only the second, and an exact
two-sided sign test on those pairs. Questions from one conversation are not
independent, so **read this table together with the next one**, which takes
the 10 conversations as the units.

| Model | Multi-turn vs one-shot | Multi-turn vs full history | Full history vs one-shot | One-shot vs Mem0, 30 | Mem0, 30 vs Mem0, 10 |
|---|---|---|---|---|---|
| Opus 5.6 | 316 / 18, p < 0.0001 | 21 / 11, p = 0.11 | 306 / 18, p < 0.0001 | 266 / 197, p = 0.0015 | 177 / 22, p < 0.0001 |
| Sonnet 5.6 | 310 / 18, p < 0.0001 | 41 / 29, p = 0.19 | 304 / 24, p < 0.0001 | 278 / 198, p = 0.0003 | 171 / 35, p < 0.0001 |
| DeepSeek V4.1 Flash 1214 | 340 / 33, p < 0.0001 | 83 / 65, p = 0.16 | 328 / 39, p < 0.0001 | 368 / 193, p < 0.0001 | 152 / 39, p < 0.0001 |
| GPT-6.2-Sol | 279 / 31, p < 0.0001 | 51 / 66, p = 0.20 | 295 / 32, p < 0.0001 | 326 / 194, p < 0.0001 | 153 / 25, p < 0.0001 |
| GPT-6-Luna | 282 / 42, p < 0.0001 | 120 / 111, p = 0.60 | 310 / 79, p < 0.0001 | 347 / 189, p < 0.0001 | 127 / 52, p < 0.0001 |
| Haiku 5.5 | 341 / 81, p < 0.0001 | 282 / 115, p < 0.0001 | 285 / 192, p < 0.0001 | 361 / 216, p < 0.0001 | 174 / 84, p < 0.0001 |

Difference in points with a 95% interval from resampling whole conversations
(10,000 times); then the conversations where the first arm is better / where
the second is, and an exact two-sided sign test on those. With 10
conversations, p = 0.002 is the smallest value this test can give.

| Model | Multi-turn vs one-shot | Multi-turn vs full history | One-shot vs Mem0, 30 |
|---|---|---|---|
| Opus 5.6 | +19.4 (+17.6 to +21.6); 10 / 0, p = 0.002 | +0.6 (+0.2 to +1.2); 7 / 1, p = 0.070 | +4.5 (+0.7 to +7.9); 7 / 2, p = 0.18 |
| Sonnet 5.6 | +19.0 (+16.9 to +21.4); 10 / 0, p = 0.002 | +0.8 (−0.2 to +1.8); 6 / 3, p = 0.51 | +5.2 (+1.0 to +9.0); 7 / 3, p = 0.34 |
| DeepSeek V4.1 Flash 1214 | +19.9 (+17.4 to +22.3); 10 / 0, p = 0.002 | +1.2 (−0.6 to +3.0); 5 / 4, p = 1.00 | +11.4 (+6.0 to +16.5); 9 / 1, p = 0.021 |
| GPT-6.2-Sol | +16.1 (+14.7 to +17.5); 10 / 0, p = 0.002 | −1.0 (−2.4 to +0.6); 3 / 7, p = 0.34 | +8.6 (+5.0 to +12.0); 9 / 1, p = 0.021 |
| GPT-6-Luna | +15.6 (+12.9 to +18.0); 10 / 0, p = 0.002 | +0.6 (−2.3 to +3.4); 5 / 5, p = 1.00 | +10.3 (+7.3 to +13.1); 10 / 0, p = 0.002 |
| Haiku 5.5 | +16.9 (+14.5 to +19.4); 10 / 0, p = 0.002 | +10.8 (+8.8 to +12.6); 10 / 0, p = 0.002 | +9.4 (+5.7 to +12.9); 9 / 0, p = 0.004 |

### By category

Mean of the six models.

| Arm | Multi-hop (282) | Temporal (321) | Open-domain (96) | Single-hop (841) |
|---|---:|---:|---:|---:|
| Mem0, 10 per speaker | 46.6% | 49.7% | 41.8% | 60.5% |
| Mem0, 30 per speaker | 60.6% | 53.3% | 47.0% | 67.6% |
| LORE one-shot | 57.7% | 73.1% | 45.1% | 76.3% |
| LORE multi-turn | 77.8% | 88.4% | 70.8% | 93.4% |
| Full history | 82.6% | 82.9% | 60.8% | 91.1% |

Temporal questions separate Mem0 from LORE most. Going from 10 to 30
memories per speaker helps Mem0 most on multi-hop questions, where it then
scores 60.6% against 57.7% for one-shot LORE. Multi-turn LORE scores 77.8%
there and the full history 82.6%.

### Token F1

LoCoMo's own token F1 against the gold answer, as a second number. It scores
a right answer in other words as wrong (a date in another format can score
0), and multi-turn answers are longer, which lowers their F1 more than their
accuracy.

| Model | Mem0, 10 | Mem0, 30 | One-shot | Multi-turn | Full history |
|---|---:|---:|---:|---:|---:|
| Opus 5.6 | 45.6 | 51.7 | 60.6 | 71.1 | 74.3 |
| Sonnet 5.6 | 42.4 | 48.0 | 55.7 | 61.9 | 69.1 |
| DeepSeek V4.1 Flash 1214 | 35.8 | 41.3 | 50.4 | 57.5 | 64.8 |
| GPT-6.2-Sol | 40.3 | 46.1 | 52.6 | 62.3 | 65.8 |
| GPT-6-Luna | 38.4 | 41.7 | 49.8 | 56.4 | 60.2 |
| Haiku 5.5 | 32.7 | 35.0 | 44.2 | 44.3 | 46.4 |

## Tokens per question

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../assets/benchmark/locomo-0.62.53-tokens-dark.svg">
  <img src="../assets/benchmark/locomo-0.62.53-tokens.svg" width="900" alt="Bar chart of o200k tokens sent per question on LoCoMo's 10 conversations: full history 20,533; Mem0 at 30 memories per speaker 1,898 and at 10 per speaker 812; LORE one-shot 1,309; LORE multi-turn 7,299 to 16,231 by model.">
</picture>

Every token number is o200k, one tokenizer for every model: the text sent to
the model, that is the instructions, the memory or history and the question.
Multi-turn adds up every model call of a question, each of which resends the
conversation with the model's commands and LORE's output. Left out: the CLIs'
own prompts, tool definitions and hidden reasoning. One-shot, full history
and both Mem0 arms send the same text to every model.

| Arm | o200k tokens per question | Against the full history |
|---|---:|---:|
| Full history | 20,533 | 100% |
| Mem0, 30 per speaker | 1,898 | 9.2% |
| Mem0, 10 per speaker | 812 | 4.0% |
| LORE one-shot | 1,309 | 6.4% |
| LORE multi-turn | 7,299 (Haiku 5.5) to 16,231 (DeepSeek V4.1 Flash 1214) | 35.5–79.0% |

| Model | lore commands per question | Opened a session | Opened a session with the evidence | o200k tokens per question |
|---|---:|---:|---:|---:|
| Opus 5.6 | 3.1 | 46.5% | 44.8% | 10,120 |
| Sonnet 5.6 | 2.8 | 82.5% | 77.8% | 8,971 |
| DeepSeek V4.1 Flash 1214 | 4.3 | 91.9% | 84.9% | 16,231 |
| GPT-6.2-Sol | 2.7 | 99.9% | 92.2% | 11,058 |
| GPT-6-Luna | 2.2 | 76.9% | 66.6% | 12,739 |
| Haiku 5.5 | 2.7 | 78.6% | 69.0% | 7,299 |

Multi-turn, per model: commands that ran (at most 10), the share of questions
where the model read a session (`lore session`), and the share where it read a
session holding the question's evidence. These conversations are short for a
memory benchmark (12,082–23,172 o200k tokens), so the full history fits
easily into every model's context, and the token savings are smaller than on
LongMemEval_S.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../assets/benchmark/locomo-0.62.53-tradeoff-dark.svg">
  <img src="../assets/benchmark/locomo-0.62.53-tradeoff.svg" width="900" alt="Bar chart of extra o200k tokens per additional right answer over LORE one-shot on LoCoMo's 10 conversations: multi-turn 35,500 to 74,900 per right answer by model; full history 102,400 to 128,200, and 318,300 for Haiku 5.5.">
</picture>

What one more right answer costs, starting from one-shot LORE, the cheapest
LORE arm, which beats Mem0 at either depth: extra o200k tokens on all 1,540 questions
divided by the right answers gained. Multi-turn buys a right answer for fewer
tokens than the full history for every model.

## Method

- **Data.** `data/locomo10.json` of
  [snap-research/locomo](https://github.com/snap-research/locomo) at commit
  cbfbc1d (sha256 79fa87e9…), CC BY-NC 4.0. All 10 conversations;
  categories 1–4 read from the file's labels and the authors'
  evaluation code (1 multi-hop, 2 temporal, 3 open-domain, 4 single-hop);
  gold answers unchanged, including the ones published audits call wrong.
  "Today" is the date of the conversation's last session.
- **Messages.** Each turn is one message, beginning with the speaker's name;
  an image turn carries the caption the dataset provides. The same text goes
  to every arm.
- **LORE 0.62.53** (the binary of the LongMemEval run). One store per
  conversation: each session a transcript, one person's turns as user
  messages and the other's as assistant messages, indexed and reviewed
  session by session (reviewer: Claude Haiku 5.5 through Claude Code). The
  review kept 1 belief for one conversation and none for the others. One-shot:
  one `lore ask <question>`, its belief lines and 24 best-matching message
  excerpts, each shown with its date and speaker. Multi-turn: the model starts
  from the store's `lore snapshot` and runs at most 10 of `lore search`,
  `lore session` and `lore ask`, on a fresh copy of the store.
- **Mem0 1.0.11** without its graph, gpt-4.1-mini, text-embedding-3-small.
  Its extraction reads facts from user messages only, so each conversation
  is added twice, once with each speaker as the user, as in Mem0's own LoCoMo
  evaluation; one add per session. Each question searches both speakers: 10
  or 30 memories each, from the same stores. Mem0's own answer prompt is not
  used.
- **Prompt.** One answer prompt for every arm and model: the memory first,
  then today's date, then the question; a short answer is asked for. The
  multi-turn system text adds the three commands.
- **Models.** Sonnet 5.6, Opus 5.6 and Haiku 5.5 through Claude Code, GPT-6.2-Sol
  and GPT-6-Luna through the Codex CLI (multi-turn: the three commands as MCP
  tools, nothing else), DeepSeek V4.1 Flash 1214 through its API (multi-turn:
  the three commands as function tools); reasoning effort low.
- **Judge.** gpt-4o-2024-08-06 with `ACCURACY_PROMPT` from Mem0's evaluation
  code (`evaluation/metrics/llm_judge.py`, commit aae5989), json mode,
  temperature 0; Mem0's code ran it on gpt-4o-mini. Identical prompts are
  judged once. 20 verdicts of the first two conversations read by hand: 18 agree, 2
  are borderline; the judge is lenient on paraphrase and on relative dates,
  strict on partial lists.
- **F1.** LoCoMo's token F1 from the authors' evaluation code.

## Limits

- **Ten conversations.** Questions from one conversation are not independent,
  so the question-level tests overstate how certain a difference is; the
  conversation-level ones have only 10 units.
- **Added in steps.** The other eight conversations and Mem0 at 30 memories
  were added after the first two conversations' results were known, with the
  setup unchanged; all are published whichever way they came out.
- **No adversarial questions** (category 5), as most evaluations do.
- **Short histories.** About 20,500 o200k tokens on average: the easy case
  for the full history, and small token savings.
- **This measures LORE's session search.** LORE's review kept almost nothing
  from chats between two friends.
- **Mem0** ran without its graph and without its own answer prompt, with
  gpt-4.1-mini, at both 10 and 30 memories per speaker.
- **The judge** is Mem0's prompt on gpt-4o-2024-08-06, not on gpt-4o-mini as
  in Mem0's code; it is lenient on paraphrase.
- **Contamination.** LoCoMo has been public since 2024; the models may have
  seen it.
- **One run** per model and arm.
