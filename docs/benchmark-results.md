# Benchmark results

Three benchmarks: [LongMemEval](#longmemeval), recall from chats with an
assistant; [LoCoMo](#locomo), recall from long conversations between two
people; and [LEDGER](#ledger), facts that changed over earlier coding
sessions.

## LongMemEval

Six models answered the 500 questions of LongMemEval_S, a public benchmark of
recall from chats with an assistant, with LORE 0.62.53 in two ways: from one
`lore ask` (one-shot), and by running `lore search`, `lore session` and
`lore ask` themselves (multi-turn), and with the full history (Sonnet 5.6 and
Opus 5.6 in this run, the other four in the earlier run). Mem0 at 10 and 30
memories, plain keyword search (BM25) and LORE without its beliefs answered
all 500 too.
[Method, all results and limits](benchmark-longmemeval.md)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../assets/benchmark/longmemeval-0.62.53-dark.svg">
  <img src="../assets/benchmark/longmemeval-0.62.53.svg" width="900" alt="Bar chart of accuracy on the 500 LongMemEval_S questions for six models, sorted by multi-turn: Mem0 at 30 memories 64.0 to 77.2%, keyword search (BM25) 70.8 to 82.6%, LORE 0.62.53 one-shot 71.6 to 88.0%, multi-turn 67.4 to 98.8%, and the same model's full history: Sonnet 5.6 97.2%, Opus 5.6 98.8%, Haiku 5.5 83.4%, GPT-6.2-Sol 93.8%, GPT-6-Luna 74.6%, DeepSeek V4.1 Flash 1214 89.2%.">
</picture>

<details>
<summary>What the numbers show</summary>

- **One-shot LORE 0.62.53 scores 71.6–88.0%,** against 45.8–56.2% for LORE
  0.62.50 in the earlier run. It sends 3,017 o200k tokens per question, 97.1%
  fewer than the full history's 103,705; both are the same for every model.
- **Multi-turn scores 67.4–98.8%** and beats one-shot for five of six models;
  Opus 5.6 reaches 98.8% and Sonnet 5.6 98.0%. For Sonnet 5.6, Opus 5.6,
  Haiku 5.5 and DeepSeek V4.1 Flash 1214 it shows no significant difference
  from the same model's full history (p = 0.31–1), at 9.4–20.5% of its o200k
  tokens; that is not proof that they are equal. GPT-6.2-Sol and GPT-6-Luna
  stay below their full history, and one-shot is below it for all but
  GPT-6-Luna. GPT-6-Luna ran about one command per question and scored lower
  than one-shot (p = 0.029). Multi-turn sends 3.2–7.0
  times as many o200k tokens as one-shot, because each model call resends the
  conversation.
- **Keyword search and Mem0 on all 500.** Plain keyword search (BM25) with as
  many tokens as one-shot scores 70.8–82.6%; one-shot LORE beats it for four
  of the six models (22–33 more right), and most of LORE's gain over 0.62.50
  is what keyword search with that much text gives already. Mem0 scores
  65.6–74.0% at 10 memories and 64.0–77.2% at 30, below keyword search and
  one-shot LORE for every model. Without its beliefs, one-shot LORE scores the
  same within the noise.
- **Earlier run (LORE 0.62.50, seven models):** 45.8–56.2% against
  74.6–96.2% for the full history and 5.8–6.4% with no memory; Mem0 scored
  higher than LORE 0.62.50 where both ran.

</details>

## LoCoMo

Six models answered **1,540 questions on all 10 conversations of LoCoMo**, a
public benchmark of recall from long conversations between two people
(categories 1–4, without the adversarial category), in five ways: with LORE
0.62.53 from one `lore ask` (one-shot) and by running `lore` themselves
(multi-turn), with the full conversation, and with Mem0 at 10 and at 30
memories per speaker.
[Method, all results and limits](benchmark-locomo.md)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../assets/benchmark/locomo-0.62.53-dark.svg">
  <img src="../assets/benchmark/locomo-0.62.53.svg" width="900" alt="Bar chart of accuracy on LoCoMo's 10 conversations, 1,540 questions, for six models: Mem0 at 30 memories per speaker 54.9 to 72.1%, LORE 0.62.53 one-shot 64.4 to 76.6%, multi-turn 81.2 to 96.0%, full history 70.4 to 95.3%.">
</picture>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../assets/benchmark/locomo-0.62.53-tokens-dark.svg">
  <img src="../assets/benchmark/locomo-0.62.53-tokens.svg" width="900" alt="Bar chart of o200k tokens sent per question on LoCoMo's 10 conversations: full history 20,533; Mem0 at 30 memories per speaker 1,898 and at 10 per speaker 812; LORE one-shot 1,309; LORE multi-turn 7,299 to 16,231 by model.">
</picture>

<details>
<summary>What the numbers show</summary>

- **Multi-turn LORE scores 81.2–96.0%,** 15.6–19.9 points above one-shot for
  every model, at 36–79% of the full history's o200k tokens. Its lead over
  the full history (70.4–95.3%) is significant only for Haiku 5.5 (81.2%
  against 70.4%, in all 10 conversations); for the other five the two are
  within 1.2 points, and for GPT-6.2-Sol the full history is ahead.
- **One-shot LORE scores 64.4–76.6%** with 1,309 o200k tokens per question,
  6% of the full history's 20,533, and stays below the full history for every
  model, by 6.0–18.8 points.
- **Mem0 at 30 memories per speaker,** its own published depth, scores
  4.9–10.1 points better than at 10; **LORE one-shot is 4.5–11.4 points
  ahead** for every model, with fewer tokens (1,309 against 1,898). The lead
  is smallest for Opus 5.6 and Sonnet 5.6, where Mem0 is ahead in 2 and 3 of
  the 10 conversations, and on multi-hop questions Mem0 at 30 is slightly
  ahead (60.6% against 57.7% on average). Mem0 ran with gpt-4.1-mini, without its graph and without its own
  answer prompt.
- **This measures LORE's session search:** its review kept one belief for one
  conversation and none for the other nine.
- **Limits.** Questions within a conversation are not independent, so the
  method page also tests with the 10 conversations as units. The histories are
  short (about 20,500 o200k tokens), and LoCoMo has been public since 2024.
  The judge is gpt-4o-2024-08-06 with Mem0's LoCoMo prompt. LoCoMo: Maharana
  et al., ACL 2024, CC BY-NC 4.0.

</details>

## LEDGER

On 24 December 2026 LORE 0.62.53 answered the synthetic coding questions of
the earlier LEDGER runs again: 300 questions about facts that changed over
earlier coding sessions, on short and long histories, and 96 on histories
padded to 200,000 tokens. Six models answered: Sonnet 5.6, Opus 5.6, Haiku
5.5, GPT-6.2-Sol, GPT-6-Luna and DeepSeek V4.1 Flash 1214, each also with its
full history. Only the binary that builds LORE's evidence changed; the
questions, prompts and scoring are the earlier runs'. Questions come from the
[LEDGER](https://arxiv.org/abs/2611.20927) generator (Islam et al., 2026);
some have no answer, and "don't know" is then right.
[Method, tests and data](benchmark.md#lore-06253)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../assets/benchmark/ledger-0.62.53-dark.svg">
  <img src="../assets/benchmark/ledger-0.62.53.svg" width="960" alt="Bar charts of accuracy per model, models sorted by LORE 0.62.53, with Mem0 (coding prompt, 30 memories), the same model's LORE 0.62.45 and its full history. On the 300 questions LORE 0.62.53 scores 86.0 to 93.7%, the full history 85.7 to 99.0% and Mem0 65.3 to 66.7%. On the 96 questions at 200,000 tokens LORE 0.62.53 scores 84.4 to 93.8%, the same as LORE 0.62.45 for five models, the full history 68.8 to 97.9% and Mem0 58.3 to 61.5%.">
</picture>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../assets/benchmark/ledger-0.62.53-tokens-dark.svg">
  <img src="../assets/benchmark/ledger-0.62.53-tokens.svg" width="960" alt="Bar charts of memory tokens per question by system, in o200k tokens. Short histories: LORE 0.62.53 304, Mem0 and Mem0g 139 to 194, LORE 0.62.45 376, LORE 0.62.44 316, full history 1,066. Long histories: 505, 177 to 439, 572, 365 and 10,481. At 200,000 tokens: 1,199, Mem0 185 and 522, 1,247, 641 and 199,372.">
</picture>

<details>
<summary>What the numbers show</summary>

- **The 300 questions.** LORE 0.62.53 scores 86.0–93.7%. No model improves
  significantly over its own LORE 0.62.45 answers: the six models answer 0–4
  more questions right net (p ≥ 0.22). Against LORE 0.62.44, Haiku 5.5,
  GPT-6.2-Sol and GPT-6-Luna answer 9–13 more right, a significant difference
  for Haiku and GPT-6.2-Sol.
- **Against the full history** over all 300, five of six models show no
  significant difference. Opus 5.6 is the exception: its full history is
  clearly better, 99.0% against 93.7% with LORE (1 question gained, 17 lost,
  p = 0.0001), mostly on long histories (99.3% against 92.7%).
- **Fewer wrong values.** LORE states a wrong value less often than the full
  history for five of six models, significantly for Haiku 5.5 (6 against 21,
  p = 0.002) and DeepSeek V4.1 Flash 1214 (10 against 29, p = 0.0003); Opus
  5.6 states 6 against 3. Precision is 90.4–97.1% with LORE and 86.2–98.6%
  with the full history.
- **At 200,000 tokens** LORE 0.62.53 scores 84.4–93.8%. Five
  models score exactly what they score with LORE 0.62.45 and DeepSeek V4.1
  Flash 1214 one question less, so 0.62.53 is no improvement there. Against the full history, with the 21
  histories weighted equally, Sonnet 5.6 (−3.1 points, 95% interval −9.6 to
  3.4), Opus 5.6 (−4.0, −9.4 to 1.3), GPT-6.2-Sol (−3.1, −10.2 to 4.0) and
  DeepSeek V4.1 Flash 1214 (+1.4, −7.0 to 9.8) show no significant
  difference, with 1/166 of the full history's memory tokens; that is not
  proof that they are equal. LORE leads by 18.8 points for Haiku 5.5 (7.9 to
  29.7) and by 12.9 for GPT-6-Luna (0.6 to 25.1, borderline and uncorrected). These questions shaped
  0.62.45.
- **Against Mem0** with the coding prompt every model is far ahead with LORE:
  21–28 points on the 300 questions and 25–34 at 200,000 tokens, with 10 or
  30 memories per question. Giving Mem0 30 memories instead of 10 adds at most
  2 right answers per model: it says "don't know" to 71–76 of the 220
  questions that have an answer, LORE to 13–23.
- **Tokens.** LORE 0.62.53 adds 304 o200k tokens per question on short
  histories and 505 on long ones, 71% and 95% fewer than the full history and
  12–19% fewer than LORE 0.62.45; at 200,000 tokens 1,199 against 199,372.
  With no memory every model scores 26.7%.
- **When it was answered.** Sonnet 5.6, Opus 5.6 and DeepSeek V4.1 Flash 1214
  answered LORE 0.62.45's and Mem0's stored evidence on 24 December, after
  the other results were known. The earlier DeepSeek rows below are V4.1
  Flash 1017, an earlier version under the same API alias.

Accuracy counts right answers, including a right "don't know", over all
questions. Recall counts right values over the questions that have one.
Precision counts right values over the answers that state a value. Memory
tokens are o200k tokens of the memory or history text each system adds per
question, the same for every model: each memory line or history event counted
on its own, without the instructions and each CLI's own prompt. The assembled
Memory block of the prompt is about 4% larger because of its bullets and line
breaks. LongMemEval counts all the text sent, instructions included.
Providers bill in their own tokenizer: Claude's counts this text as 1.43–1.54
times as many tokens, GPT's and DeepSeek's as 1.0–1.06 times. These 300
questions played no part in designing 0.62.45 or 0.62.53.

</details>

<details>
<summary>Numbers behind the charts (LORE 0.62.53 / LORE 0.62.45 / full history)</summary>

| Memory per question, o200k tokens | Short histories | Long histories | 200,000 tokens |
|---|---:|---:|---:|
| LORE 0.62.53 | 304 | 505 | 1,199 |
| LORE 0.62.45 | 376 | 572 | 1,247 |
| LORE 0.62.44 | 316 | 365 | 641 |
| Mem0 | 139 | 185 | — |
| Mem0g | 181 | 260 | — |
| Mem0, coding prompt | 152 | 177 | 185 |
| Mem0, coding prompt, 30 memories | 182 | 439 | 522 |
| Mem0g, coding prompt | 194 | 257 | — |
| Full history | 1,066 | 10,481 | 199,372 |

| Model | Accuracy, short | Accuracy, long | Recall, short | Recall, long | Precision, short | Precision, long |
|---|---:|---:|---:|---:|---:|---:|
| Opus 5.6 | 94.7 / 94.7 / 98.7 | 92.7 / 90.0 / 99.3 | 92.7 / 92.7 / 98.2 | 90.1 / 86.5 / 99.1 | 97.1 / 97.1 / 98.2 | 97.1 / 95.0 / 99.1 |
| GPT-6.2-Sol | 94.0 / 94.0 / 93.3 | 91.3 / 90.0 / 94.0 | 91.7 / 91.7 / 90.8 | 89.2 / 86.5 / 92.8 | 96.2 / 96.2 / 90.8 | 96.1 / 96.0 / 94.5 |
| Haiku 5.5 | 92.7 / 92.7 / 91.3 | 92.0 / 90.0 / 90.7 | 89.9 / 89.9 / 88.1 | 89.2 / 86.5 / 88.3 | 97.0 / 96.1 / 88.9 | 97.1 / 96.0 / 90.7 |
| Sonnet 5.6 | 93.3 / 94.0 / 94.0 | 90.7 / 90.0 / 95.3 | 90.8 / 91.7 / 91.7 | 87.4 / 86.5 / 93.7 | 95.2 / 96.2 / 91.7 | 97.0 / 96.0 / 96.3 |
| DeepSeek V4.1 Flash 1214 | 92.0 / 92.0 / 88.0 | 90.0 / 88.7 / 88.7 | 89.0 / 89.9 / 83.5 | 87.4 / 84.7 / 86.5 | 93.3 / 93.3 / 84.3 | 95.1 / 94.9 / 88.1 |
| GPT-6-Luna | 86.7 / 87.3 / 84.7 | 85.3 / 82.7 / 86.7 | 81.7 / 82.6 / 78.9 | 81.1 / 77.5 / 82.0 | 89.0 / 90.9 / 83.5 | 91.8 / 87.8 / 90.1 |

| Model, 200,000 tokens | Accuracy | Recall | Precision |
|---|---:|---:|---:|
| Opus 5.6 | 93.8 / 93.8 / 97.9 | 92.0 / 92.0 / 98.7 | 98.6 / 98.6 / 98.7 |
| Sonnet 5.6 | 91.7 / 91.7 / 94.8 | 89.3 / 89.3 / 96.0 | 97.1 / 97.1 / 94.7 |
| GPT-6.2-Sol | 91.7 / 91.7 / 94.8 | 89.3 / 90.7 / 94.7 | 97.1 / 95.8 / 94.7 |
| DeepSeek V4.1 Flash 1214 | 90.6 / 91.7 / 88.5 | 88.0 / 89.3 / 85.3 | 94.3 / 94.4 / 87.7 |
| Haiku 5.5 | 87.5 / 87.5 / 68.8 | 84.0 / 84.0 / 62.7 | 94.0 / 94.0 / 74.6 |
| GPT-6-Luna | 84.4 / 84.4 / 71.9 | 80.0 / 80.0 / 66.7 | 89.6 / 89.6 / 80.6 |
| Sonnet 5.6, Mem0 | 59.4 | 48.0 | 80.0 |
| Opus 5.6, Mem0 | 59.4 | 48.0 | 80.0 |
| DeepSeek V4.1 Flash 1214, Mem0 | 59.4 | 48.0 | 80.0 |

| Model | 300 questions: Mem0, 10 | Mem0, 30 | LORE 0.62.53 | LORE vs Mem0, 30 | 200,000 tokens: Mem0, 10 | Mem0, 30 | LORE 0.62.53 | LORE vs Mem0, 30 |
|---|---:|---:|---:|---|---:|---:|---:|---|
| Opus 5.6 | 66.0 | 66.7 | 93.7 | 90 / 9 | 59.4 | 60.4 | 93.8 | 33 / 1 |
| GPT-6.2-Sol | 65.0 | 65.3 | 92.7 | 92 / 10 | 58.3 | 59.4 | 91.7 | 32 / 1 |
| Haiku 5.5 | 65.3 | 65.3 | 92.3 | 91 / 10 | 58.3 | 58.3 | 87.5 | 31 / 3 |
| Sonnet 5.6 | 66.0 | 66.3 | 92.0 | 88 / 11 | 59.4 | 60.4 | 91.7 | 31 / 1 |
| DeepSeek V4.1 Flash 1214 | 66.0 | 66.0 | 91.0 | 86 / 11 | 59.4 | 61.5 | 90.6 | 30 / 2 |
| GPT-6-Luna | 65.0 | 65.3 | 86.0 | 80 / 18 | 59.4 | 59.4 | 84.4 | 27 / 3 |

Accuracy in percent with Mem0 (coding prompt) at 10 and at 30 memories per
question; the last column of each set: questions only LORE got right / only
Mem0 at 30 (p < 0.0001 for every model).

| LORE 0.62.53 against, all 300 | LORE 0.62.45 | LORE 0.62.44 | Full history |
|---|---|---|---|
| Opus 5.6 | 5 / 1, p = 0.22 | — | 1 / 17, p = 0.0001 |
| GPT-6.2-Sol | 3 / 1, p = 0.63 | 12 / 2, p = 0.013 | 12 / 15, p = 0.70 |
| Haiku 5.5 | 4 / 1, p = 0.38 | 15 / 2, p = 0.002 | 19 / 15, p = 0.61 |
| Sonnet 5.6 | 3 / 3, p = 1 | — | 10 / 18, p = 0.18 |
| DeepSeek V4.1 Flash 1214 | 5 / 3, p = 0.73 | — | 24 / 16, p = 0.27 |
| GPT-6-Luna | 12 / 9, p = 0.66 | 17 / 8, p = 0.11 | 27 / 26, p = 1 |

| LORE 0.62.53 against, 200,000 tokens | LORE 0.62.45 | Full history | Mem0, coding prompt, 10 memories |
|---|---|---|---|
| Opus 5.6 | 0 / 0, p = 1 | 1 / 5, p = 0.22 | 34 / 1, p < 0.0001 |
| Sonnet 5.6 | 0 / 0, p = 1 | 3 / 6, p = 0.51 | 32 / 1, p < 0.0001 |
| GPT-6.2-Sol | 1 / 1, p = 1 | 3 / 6, p = 0.51 | 33 / 1, p < 0.0001 |
| DeepSeek V4.1 Flash 1214 | 0 / 1, p = 1 | 8 / 6, p = 0.79 | 32 / 2, p < 0.0001 |
| Haiku 5.5 | 1 / 1, p = 1 | 24 / 6, p = 0.001 | 31 / 3, p < 0.0001 |
| GPT-6-Luna | 3 / 3, p = 1 | 18 / 6, p = 0.023 | 27 / 3, p < 0.0001 |

Questions only LORE 0.62.53 got right / only the other got right, exact
two-sided sign test, uncorrected; models sorted by LORE 0.62.53. — not run
with this model. Comparisons with the 5.5 models and with DeepSeek V4.1 Flash
1017 are in the [method](benchmark.md#lore-06253).

</details>

### Earlier results: LORE 0.62.44 and 0.62.45

Ten models answered the 300 questions once with LORE 0.62.44 session search
and once with the full history pasted in, on 13–14 December 2026. The Claude
5.5, GPT and DeepSeek models also answered with LORE 0.62.45, Mem0 and Mem0g.
The DeepSeek models (DeepSeek-V4-Pro-0813 and DeepSeek-V4.1-Flash-1017) were
added after the first publication; the GPT models' LORE 0.62.45, Mem0 and
Mem0g answers, written in the same period, are first published with the LORE
0.62.53 results, with their numbers in
[`benchmark/2026-12-ledger-0.62.53.json`](benchmark/2026-12-ledger-0.62.53.json).
The sections on Mem0 and on long histories below belong to these earlier
runs. [Method, limits and data](benchmark.md)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../assets/benchmark/quality-dark.svg">
  <img src="../assets/benchmark/quality.svg" width="960" alt="Dot charts of accuracy, recall and precision for ten models on an axis from 40%, short and long histories: LORE 0.62.44, and for the Claude, GPT and DeepSeek models LORE 0.62.45, Mem0 and Mem0g, against the full history. On long histories LORE 0.62.44 trails the full history by 7 to 13 accuracy points and LORE 0.62.45 by 1 to 7; Mem0 and Mem0g with the coding prompt score 64 to 67%. A third group shows six models on histories padded to 200,000 tokens: the full history falls to 69% for Haiku and 72% for GPT-6-Luna, LORE 0.62.45, whose change came from these questions, scores 84 to 92%, and Mem0 58 to 59% for all six models.">
</picture>

<details>
<summary>What the numbers show</summary>

- **Tokens.** LORE 0.62.44 adds 316 o200k tokens per question on short
  histories and 365 on long ones, 70% and 97% fewer than the full history;
  LORE 0.62.45 adds 376 and 572, 65% and 95% fewer. The tokens of every
  system are in the table above.
- **Short histories.** LORE 0.62.44 scores at least as high as the full history
  on accuracy for every model, and higher on precision (89–98% against
  83–93%). LORE 0.62.45 stays within a point of 0.62.44 on accuracy.
- **Long histories.** The full history wins by 7–13 accuracy points against
  LORE 0.62.44. LORE 0.62.45 narrows it: Haiku 90.0% against 90.7%, Sonnet
  90.0% against 95.3%, Opus 88.0% against 95.3%, GPT-6.2-Sol 90.0% against
  94.0%, GPT-6.1-Terra 88.0% against 92.0%, GPT-6-Luna 82.7% against 86.7%,
  DeepSeek V4.1 Flash 89.3% against 90.0% and V4 Pro 87.3% against 90.7%.
- **At 200,000 tokens**, on the 96 padded questions of the run
  [below](#long-histories), LORE 0.62.45 scores 87.5–91.7% on the Claude and
  DeepSeek models and GPT-6.2-Sol and 84.4% on GPT-6-Luna; Mem0 scores
  58.3–59.4% for the eight models that answered it. The full history scores
  99.0% for Opus and 68.8% for Haiku 5.5; with the 21 histories weighted
  equally it is 7.9 points ahead for Opus (95% interval 0.7 to 15.0), 18.6
  behind for Haiku (7.7 to 29.4) and 12.6 behind for GPT-6-Luna (0.2 to 25.0,
  borderline). The other gaps are within noise. Haiku's precision with the
  full history drops to 74.6%, against 94.0% with LORE. These questions
  shaped 0.62.45.
- **Small models gain as much as large ones.** Over all 300 questions, Haiku 5.5
  with LORE 0.62.45 scores 91.3%, as high as with the full history (91.0%), on
  8% of its memory tokens. With no memory every model says "don't know" and
  scores 27%.

These 300 questions played no part in designing 0.62.45.

</details>

<details>
<summary>Numbers behind the charts (LORE 0.62.44 / LORE 0.62.45 / full history)</summary>

| Model | Accuracy, short | Accuracy, long | Recall, short | Recall, long | Precision, short | Precision, long |
|---|---:|---:|---:|---:|---:|---:|
| Opus 5.5 | 92.0 / 91.3 / 90.0 | 82.7 / 88.0 / 95.3 | 89.0 / 88.1 / 86.2 | 76.6 / 84.7 / 94.6 | 94.2 / 92.3 / 86.2 | 87.6 / 93.1 / 93.8 |
| Sonnet 5.5 | 93.3 / 92.7 / 93.3 | 84.7 / 90.0 / 95.3 | 90.8 / 89.9 / 90.8 | 79.3 / 86.5 / 93.7 | 96.1 / 93.3 / 90.8 | 90.7 / 93.2 / 96.3 |
| Haiku 5.5 | 92.7 / 92.7 / 91.3 | 83.3 / 90.0 / 90.7 | 89.9 / 89.9 / 88.1 | 77.5 / 86.5 / 88.3 | 96.1 / 96.1 / 88.9 | 90.5 / 96.0 / 90.7 |
| GPT-6.2-Sol | 94.0 / 94.0 / 93.3 | 84.7 / 90.0 / 94.0 | 91.7 / 91.7 / 90.8 | 79.3 / 86.5 / 92.8 | 97.1 / 96.2 / 90.8 | 90.7 / 96.0 / 94.5 |
| GPT-6.1-Terra | 92.0 / 92.0 / 88.7 | 82.7 / 88.0 / 92.0 | 89.0 / 89.0 / 84.4 | 76.6 / 84.7 / 89.2 | 94.2 / 93.3 / 84.4 | 88.5 / 93.1 / 91.7 |
| GPT-6-Luna | 86.7 / 87.3 / 84.7 | 79.3 / 82.7 / 86.7 | 81.7 / 82.6 / 78.9 | 72.1 / 77.5 / 82.0 | 89.0 / 90.9 / 83.5 | 84.2 / 87.8 / 90.1 |
| Gemini 4 Neon | 94.7 / — / 94.7 | 85.3 / — / 96.7 | 92.7 / — / 92.7 | 80.2 / — / 95.5 | 98.1 / — / 92.7 | 89.9 / — / 95.5 |
| Gemini 4 Hydrogen | 93.3 / — / 88.7 | 84.0 / — / 91.3 | 90.8 / — / 84.4 | 78.4 / — / 88.3 | 96.1 / — / 84.4 | 88.8 / — / 89.9 |
| DeepSeek V4 Pro 0813 | 92.0 / 92.0 / 87.3 | 83.3 / 87.3 / 90.7 | 89.0 / 89.0 / 82.6 | 77.5 / 83.8 / 87.4 | 94.2 / 93.3 / 82.6 | 87.8 / 92.1 / 89.8 |
| DeepSeek V4.1 Flash 1017 | 92.7 / 93.3 / 87.3 | 83.3 / 89.3 / 90.0 | 90.8 / 90.8 / 82.6 | 77.5 / 85.6 / 88.3 | 94.3 / 94.3 / 82.6 | 88.7 / 95.0 / 89.1 |

| Model, 200,000 tokens | Accuracy | Recall | Precision |
|---|---:|---:|---:|
| Opus 5.5 | 83.3 / 90.6 / 99.0 | 78.7 / 88.0 / 100.0 | 90.8 / 95.7 / 98.7 |
| Sonnet 5.5 | 83.3 / 91.7 / 96.9 | 78.7 / 89.3 / 97.3 | 90.8 / 94.4 / 97.3 |
| Haiku 5.5 | 79.2 / 87.5 / 68.8 | 73.3 / 84.0 / 62.7 | 88.7 / 94.0 / 74.6 |
| GPT-6.2-Sol | — / 91.7 / — | — / 90.7 / — | — / 95.8 / — |
| GPT-6-Luna | 78.1 / 84.4 / 71.9 | 72.0 / 80.0 / 66.7 | 83.1 / 89.6 / 80.6 |
| DeepSeek V4 Pro 0813 | 83.3 / 91.7 / 87.5 | 78.7 / 89.3 / 84.0 | 89.4 / 94.4 / 86.3 |
| DeepSeek V4.1 Flash 1017 | 83.3 / 89.6 / 86.5 | 78.7 / 86.7 / 84.0 | 89.4 / 91.5 / 85.1 |
| Opus 5.5, Mem0 | 59.4 | 48.0 | 80.0 |
| Sonnet 5.5, Mem0 | 59.4 | 48.0 | 75.0 |
| Haiku 5.5, Mem0 | 58.3 | 46.7 | 77.8 |
| GPT-6.2-Sol, Mem0 | 58.3 | 48.0 | 76.6 |
| GPT-6.1-Terra, Mem0 | 59.4 | 48.0 | 81.8 |
| GPT-6-Luna, Mem0 | 59.4 | 48.0 | 78.3 |
| DeepSeek V4 Pro 0813, Mem0 | 58.3 | 46.7 | 77.8 |
| DeepSeek V4.1 Flash 1017, Mem0 | 58.3 | 46.7 | 76.1 |

</details>

The data is synthetic. LORE's rule to leave file reads out of search was chosen
on these questions; on 1,187 new questions Sonnet 5.5 scored 87.7% with LORE
0.62.44 and 89.4% with 0.62.45.

### Against Mem0 and Mem0g

[Mem0](https://github.com/mem0ai/mem0) 1.0.11 and Mem0g, its graph variant,
stored the same histories: gpt-4.1-mini extracted the facts, and Neo4j held
Mem0g's graph. Opus, Sonnet and Haiku 5.5 answered from Mem0's 10 memories
closest to the question, plus Mem0g's 5 top relations, with the same prompt;
DeepSeek V4 Pro 0813 and V4.1 Flash 1017 answered the same evidence later,
and GPT-6.2-Sol, GPT-6.1-Terra and GPT-6-Luna in the same period; the GPT
answers are first published with the LORE 0.62.53 results. Mem0 and Mem0g each ran once as shipped and once with a coding extraction prompt, as LEDGER
did for Mem0. The coding prompt was added after the shipped results were
seen; the charts show it.
[Setup and limits](benchmark.md#mem0-and-mem0g)

- **LORE 0.62.45 scores 20–27 points higher.** Over all 300 questions LORE
  scored 85.0–92.0%, Mem0 65.0–66.0% and Mem0g 64.0–66.0% with the coding
  prompt, and 60.3–63.7% as shipped. The smallest gap is GPT-6-Luna's, 85.0%
  against 65.0%. LORE was right where Mem0 was wrong on 76–92 questions, the
  reverse on 10–16 (sign test, p < 10⁻⁹).
- **Mem0 loses earlier values.** It rewrites a memory in place when a fact
  changes, so it answered 3–7 of the 54 questions about a value before its
  change; LORE answered 39–47. Its other misses split about evenly between
  a wrong value and a false "don't know", where the value is not among the
  memories it returns.
- **The graph adds nothing measurable.** Mem0g and Mem0 differ by at most 10
  questions either way. The largest difference is GPT-6.2-Sol's shipped Mem0g,
  8 questions gained and 1 lost (p = 0.039, uncorrected), which does not
  survive a correction for the 32 comparisons between Mem0 configurations.
  Mem0g makes 6.6–6.9 model calls per stored
  session against Mem0's 2.0–2.2, and one more per question.
- **Mem0 sends fewer tokens and pays to store.** Mem0 adds 139–185 o200k
  tokens per question as shipped and 152–177 with the coding prompt, Mem0g
  181–260 and 194–257, against LORE 0.62.45's 376–572.
  Storing 1,000 sessions costs Mem0 $1.75 and Mem0g $3.25 at gpt-4.1-mini
  prices; LORE's session index makes no model call.
- **On padded histories** of 10,000 to 400,000 tokens, Mem0 with the coding
  prompt scored 52.1–65.6% for the eight models that answered it (Opus 5.5 to
  200,000 tokens), 16–30 points below LORE 0.62.44 at every size for the six
  that have it. [Long histories](#long-histories)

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
| DeepSeek V4 Pro 0813 | Accuracy, all 300 | 89.7 | 61.0 | 62.0 | 66.0 | 64.3 | 89.0 |
| DeepSeek V4 Pro 0813 | Accuracy, long histories | 87.3 | 60.7 | 62.0 | 66.7 | 64.0 | 90.7 |
| DeepSeek V4 Pro 0813 | Recall, all 300 | 86.4 | 46.8 | 48.2 | 53.6 | 52.7 | 85.0 |
| DeepSeek V4 Pro 0813 | Precision, all 300 | 92.7 | 81.1 | 72.6 | 80.3 | 74.4 | 86.2 |
| DeepSeek V4 Pro 0813 | Earlier values, of 54 | 46 | 4 | 5 | 4 | 5 | 48 |
| DeepSeek V4 Pro 0813 | False "don't know" | 16 | 93 | 74 | 73 | 67 | 3 |
| DeepSeek V4.1 Flash 1017 | Accuracy, all 300 | 91.3 | 61.3 | 61.7 | 65.7 | 65.7 | 88.7 |
| DeepSeek V4.1 Flash 1017 | Accuracy, long histories | 89.3 | 60.7 | 61.3 | 65.3 | 65.3 | 90.0 |
| DeepSeek V4.1 Flash 1017 | Recall, all 300 | 88.2 | 47.3 | 48.2 | 53.6 | 54.1 | 85.5 |
| DeepSeek V4.1 Flash 1017 | Precision, all 300 | 94.6 | 79.4 | 72.1 | 79.2 | 77.3 | 85.8 |
| DeepSeek V4.1 Flash 1017 | Earlier values, of 54 | 47 | 5 | 5 | 4 | 5 | 48 |
| DeepSeek V4.1 Flash 1017 | False "don't know" | 15 | 89 | 74 | 72 | 68 | 3 |
| GPT-6.2-Sol | Accuracy, all 300 | 92.0 | 61.3 | 63.7 | 65.0 | 64.7 | 93.7 |
| GPT-6.2-Sol | Accuracy, long histories | 90.0 | 60.7 | 62.7 | 65.3 | 64.0 | 94.0 |
| GPT-6.2-Sol | Recall, all 300 | 89.1 | 47.3 | 50.5 | 52.7 | 53.2 | 91.8 |
| GPT-6.2-Sol | Precision, all 300 | 96.1 | 81.9 | 76.0 | 79.5 | 76.0 | 92.7 |
| GPT-6.2-Sol | Earlier values, of 54 | 47 | 4 | 6 | 3 | 4 | 50 |
| GPT-6.2-Sol | False "don't know" | 16 | 93 | 74 | 75 | 69 | 3 |
| GPT-6.1-Terra | Accuracy, all 300 | 90.0 | 61.3 | 63.0 | 65.3 | 65.0 | 90.3 |
| GPT-6.1-Terra | Accuracy, long histories | 88.0 | 60.7 | 62.0 | 66.0 | 64.7 | 92.0 |
| GPT-6.1-Terra | Recall, all 300 | 86.8 | 47.3 | 49.5 | 52.7 | 53.2 | 86.8 |
| GPT-6.1-Terra | Precision, all 300 | 93.2 | 81.2 | 77.9 | 80.0 | 78.5 | 88.0 |
| GPT-6.1-Terra | Earlier values, of 54 | 47 | 4 | 5 | 3 | 3 | 50 |
| GPT-6.1-Terra | False "don't know" | 16 | 92 | 80 | 75 | 73 | 3 |
| GPT-6-Luna | Accuracy, all 300 | 85.0 | 60.3 | 61.7 | 65.0 | 64.3 | 85.7 |
| GPT-6-Luna | Accuracy, long histories | 82.7 | 60.0 | 62.0 | 65.3 | 65.3 | 86.7 |
| GPT-6-Luna | Recall, all 300 | 80.0 | 45.9 | 47.7 | 52.3 | 51.8 | 80.5 |
| GPT-6-Luna | Precision, all 300 | 89.3 | 80.2 | 74.5 | 77.7 | 75.0 | 86.8 |
| GPT-6-Luna | Earlier values, of 54 | 39 | 4 | 5 | 4 | 4 | 43 |
| GPT-6-Luna | False "don't know" | 24 | 94 | 79 | 72 | 69 | 16 |
| Every model | Memory tokens (o200k), short / long | 376 / 572 | 139 / 185 | 181 / 260 | 152 / 177 | 194 / 257 | 1,066 / 10,481 |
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
all of it. Mem0 with the coding prompt stored the same padded histories,
and eight models answered from it. GPT-6.2-Sol also answered with LORE
0.62.45; its answers, GPT-6.1-Terra's and GPT-6-Luna's Mem0 answers at
400,000 tokens were written in the same period and are first published with
the LORE 0.62.53 results. The chart shows the eight models with LORE 0.62.44
or the full history. [Method, tests and limits](benchmark.md#long-histories)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../assets/benchmark/long-dark.svg">
  <img src="../assets/benchmark/long.svg" width="960" alt="Line charts of accuracy against history size for Opus 5.5, Sonnet 5.5, Haiku 5.5, GPT-6-Luna, Gemini 4 Neon, Gemini 4 Hydrogen, DeepSeek V4 Pro and DeepSeek V4.1 Flash. With the full history, Haiku falls from 92% to 51% between 10,000 and 400,000 tokens and Luna from 80% to 72% at 200,000; Opus reaches 99% and the DeepSeek models stay at 86 to 91%. LORE 0.62.45 holds the Claude, Gemini and DeepSeek models at 87.5 to 93.8% and GPT-6-Luna at 82 to 88%; LORE 0.62.44 at 73 to 89%. Mem0 scores 62 to 66% at 10,000 tokens and 52 to 54% at 400,000 for the four models that have that size, and 59% at 200,000 for Opus and Luna. The Gemini models have the full history at 10,000 tokens only, GPT-6-Luna up to 200,000.">
</picture>

- **The full history degrades, but not for every model.** From 10,000 to
  400,000 tokens Haiku 5.5 fell from 91.7% to 51.0%; GPT-6-Luna fell from
  80.2% to 71.9% at 200,000. Opus 5.5 reached 99.0%, Sonnet 5.5 stayed at
  93–97% and the DeepSeek models at 86.5–90.6%.
- **LORE 0.62.45 holds 87.5–93.8% on the Claude, Gemini and DeepSeek models
  and GPT-6.2-Sol** and 82.3–87.5% on GPT-6-Luna, with about 1,200 tokens of evidence. At
  400,000 tokens Haiku 5.5 scores 90.6% against 51.0%. The DeepSeek models
  match the full history at every size, within noise, on 0.3% of its tokens at
  400,000. Sonnet 5.5 trails it by 2–7 points and Opus 5.5 by 8–9 points at
  100,000 and 200,000 tokens, outside the noise.
- **Mem0 trails LORE at every size, and the full history except where that
  degrades.** It scored 62.5–65.6% at 10,000 tokens and 52.1–54.2% at 400,000
  (seven models), 16–30 points below LORE 0.62.44 at every size. Against the
  full history the gap is 10–40 points, except for Haiku 5.5 at 400,000 tokens, where the full
  history has fallen to Mem0's level (+1.2 points, interval −11.0 to 13.4), and
  GPT-6-Luna at 200,000 (−12.6, −26.6 to 1.4). Of Mem0's own changes only the
  drop at 400,000 is outside the noise, for six of the seven models (−10.7 to
  −12.6 points, uncorrected); GPT-6.2-Sol's −10.5 points (−22.2 to 1.3) is
  within it. Every model read the same memories, stored once per size after
  the tests were fixed.
- **These questions shaped 0.62.45.** Repeated filler lines had pushed the
  hits that held the answer out of 0.62.44's 12 + 6 slots. Its gain of 7–9
  points here is therefore exploratory. On 1,187 questions not used to design
  it, Sonnet 5.5 rose from 87.7% to 89.4% (p = 0.013).
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../assets/benchmark/padded-tokens-dark.svg">
  <img src="../assets/benchmark/padded-tokens.svg" width="900" alt="Bar chart of evidence tokens per question at 10,000, 100,000, 200,000 and 400,000 tokens of history. LORE 0.62.45 uses 745 to 1,247 tokens, LORE 0.62.44 489 to 641; the full history uses the whole history, up to 398,606 tokens, so LORE saves 92% to 99.7%.">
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
| Opus 5.5 | Mem0, coding prompt | 63.5 | 61.5 | 59.4 | — |
| Opus 5.5 | Full history | 93.8 | 99.0 | 99.0 | — |
| Sonnet 5.5 | LORE 0.62.45 | 89.6 | 89.6 | 91.7 | 90.6 |
| Sonnet 5.5 | LORE 0.62.44 | 87.5 | 82.3 | 83.3 | 80.2 |
| Sonnet 5.5 | Mem0, coding prompt | 65.6 | 62.5 | 59.4 | 53.1 |
| Sonnet 5.5 | Full history | 95.8 | 96.9 | 96.9 | 92.7 |
| Haiku 5.5 | LORE 0.62.45 | 91.7 | 90.6 | 87.5 | 90.6 |
| Haiku 5.5 | LORE 0.62.44 | 85.4 | 81.2 | 79.2 | 79.2 |
| Haiku 5.5 | Mem0, coding prompt | 62.5 | 60.4 | 58.3 | 52.1 |
| Haiku 5.5 | Full history | 91.7 | 84.4 | 68.8 | 51.0 |
| GPT-6-Luna | LORE 0.62.45 | 87.5 | 84.4 | 84.4 | 82.3 |
| GPT-6-Luna | LORE 0.62.44 | 82.3 | 76.0 | 78.1 | 72.9 |
| GPT-6-Luna | Mem0, coding prompt | 64.6 | 60.4 | 59.4 | 53.1 |
| GPT-6-Luna | Full history | 80.2 | 81.2 | 71.9 | — |
| GPT-6.2-Sol | LORE 0.62.45 | 90.6 | 90.6 | 91.7 | 91.7 |
| GPT-6.2-Sol | Mem0, coding prompt | 63.5 | 60.4 | 58.3 | 53.1 |
| GPT-6.1-Terra | Mem0, coding prompt | 64.6 | 61.5 | 59.4 | 53.1 |
| Gemini 4 Neon | LORE 0.62.45 | 92.7 | 91.7 | 93.8 | 93.8 |
| Gemini 4 Neon | LORE 0.62.44 | 88.5 | 82.3 | 84.4 | 83.3 |
| Gemini 4 Neon | Full history | 97.9 | — | — | — |
| Gemini 4 Hydrogen | LORE 0.62.45 | 91.7 | 91.7 | 92.7 | 92.7 |
| Gemini 4 Hydrogen | LORE 0.62.44 | 87.5 | 82.3 | 83.3 | 82.3 |
| Gemini 4 Hydrogen | Full history | 92.7 | — | — | — |
| DeepSeek V4 Pro 0813 | LORE 0.62.45 | 90.6 | 89.6 | 91.7 | 91.7 |
| DeepSeek V4 Pro 0813 | LORE 0.62.44 | 87.5 | 82.3 | 83.3 | 82.3 |
| DeepSeek V4 Pro 0813 | Mem0, coding prompt | 65.6 | 61.5 | 58.3 | 54.2 |
| DeepSeek V4 Pro 0813 | Full history | 88.5 | 90.6 | 87.5 | 90.6 |
| DeepSeek V4.1 Flash 1017 | LORE 0.62.45 | 91.7 | 89.6 | 89.6 | 91.7 |
| DeepSeek V4.1 Flash 1017 | LORE 0.62.44 | 86.5 | 82.3 | 83.3 | 82.3 |
| DeepSeek V4.1 Flash 1017 | Mem0, coding prompt | 63.5 | 63.5 | 58.3 | 53.1 |
| DeepSeek V4.1 Flash 1017 | Full history | 90.6 | 89.6 | 86.5 | 86.5 |
| Every model | No memory | 21.9 | 21.9 | 21.9 | 21.9 |
| | LORE 0.62.45 evidence, tokens | 745 | 1,200 | 1,247 | 1,220 |
| | LORE 0.62.44 evidence, tokens | 489 | 611 | 641 | 641 |
| | Mem0 evidence, tokens | 177 | 184 | 185 | 187 |
| | Full history, tokens | 9,651 | 99,229 | 199,372 | 398,606 |

— not measured. GPT-6-Luna at 400,000 tokens and the Gemini models above 10,000
have no full history: the history is over Luna's context window and over
Antigravity's message limit. GPT-6.2-Sol and GPT-6.1-Terra have no LORE
0.62.44 or full-history answers at these sizes; GPT-6.2-Sol's full history at
200,000 tokens is in the LORE 0.62.53 results above.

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
