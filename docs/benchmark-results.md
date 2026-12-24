# Benchmark results

Two benchmarks: [LongMemEval](#longmemeval), recall from chats with an
assistant, and [LEDGER](#ledger), facts that changed over earlier coding
sessions.

## LongMemEval

Six models answered the 500 questions of LongMemEval_S, a public benchmark of
recall from chats with an assistant, with LORE 0.62.53 in two ways: from one
`lore ask` (one-shot), and by running `lore search`, `lore session` and
`lore ask` themselves (multi-turn), and with the full history (Sonnet 5.6 and
Opus 5.6 in this run, the other four in the earlier run).
[Method, all results and limits](benchmark-longmemeval.md)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../assets/benchmark/longmemeval-0.62.53-dark.svg">
  <img src="../assets/benchmark/longmemeval-0.62.53.svg" width="900" alt="Bar chart of accuracy on the 500 LongMemEval_S questions for six models with LORE 0.62.53, one-shot and multi-turn, and the same model's full history. One-shot: 71.6 to 88.0%. Multi-turn: 67.4 to 98.8%. Full history: Sonnet 5.6 97.2%, Opus 5.6 98.8%, Haiku 5.5 83.4%, GPT-6.2-Sol 93.8%, GPT-6-Luna 74.6%, DeepSeek V4.1 Flash 1214 89.2%.">
</picture>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../assets/benchmark/longmemeval-0.62.53-mem0-dark.svg">
  <img src="../assets/benchmark/longmemeval-0.62.53-mem0.svg" width="900" alt="Bar chart of accuracy on the 150 LongMemEval_S questions Mem0 answered. Mem0: 62.7 to 70.7%. LORE 0.62.53 one-shot: 72.0 to 90.7%. Multi-turn: 64.7 to 99.3%. Full history: 78.7 to 98.7%.">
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
- **One-shot LORE 0.62.53 answers more questions right than Mem0** on 150
  questions for every model, by 9–30 (outside the noise for four of six),
  with 2,731 o200k tokens of evidence against Mem0's 223.
- **Earlier run (LORE 0.62.50, seven models):** 45.8–56.2% against
  74.6–96.2% for the full history and 5.8–6.4% with no memory; Mem0 scored
  higher than LORE 0.62.50 where both ran.

</details>

## LEDGER

Ten models answered 300 synthetic questions about facts that changed over
earlier coding sessions, once with LORE 0.62.44 session search and once with
the full history pasted in. Opus, Sonnet and Haiku 5.5 and two DeepSeek models
also answered with LORE 0.62.45, Mem0 and Mem0g; the DeepSeek models (DeepSeek-V4-Pro-0813
and DeepSeek-V4.1-Flash-1017) were added after the first publication. LORE 0.62.45 follows for the other models when
their usage windows reset. Questions come from the [LEDGER](https://arxiv.org/abs/2611.20927)
generator; some have no answer, and "don't know" is then right.
[Method, limits and data](benchmark.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../assets/benchmark/tokens-dark.svg">
  <img src="../assets/benchmark/tokens.svg" width="900" alt="Bar chart of memory tokens per question for ten models. LORE 0.62.44 adds 330 to 530 tokens and LORE 0.62.45 400 to 830 for the Claude and DeepSeek models; Mem0 adds 170 to 260 and Mem0g 220 to 430; the full history adds 1,100 to 1,500 on short histories and 10,900 to 14,900 on long ones.">
</picture>

- **Tokens.** LORE 0.62.44 adds 330–530 input tokens per question, 70–73%
  fewer than the full history on short histories and 96–97% fewer on long
  ones. LORE 0.62.45 adds 552 and 831 for the Claude models and 398 and 607 for
  the DeepSeek models: 64–65% and 94–95% fewer.
- **Same evidence for every model.** Models that share a tokenizer show the same
  counts. Counts are the input the CLI or API reported minus the input with no
  memory.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../assets/benchmark/quality-dark.svg">
  <img src="../assets/benchmark/quality.svg" width="960" alt="Dot charts of accuracy, recall and precision for ten models on an axis from 40%, short and long histories: LORE 0.62.44, and for the Claude and DeepSeek models LORE 0.62.45, Mem0 and Mem0g, against the full history. On long histories LORE 0.62.44 trails the full history by 7 to 13 accuracy points and LORE 0.62.45 by 1 to 7; Mem0 and Mem0g score 64 to 67%. A third group shows six models on histories padded to 200,000 tokens: the full history falls to 69% for Haiku and 72% for GPT-6-Luna, LORE 0.62.45, whose change came from these questions, scores 84 to 92%, and Mem0 58 to 59% for all six models.">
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
  DeepSeek models and 84.4% on GPT-6-Luna; Mem0 scores 58.3–59.4% for all six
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
| DeepSeek V4 Pro 0813 | 334 / 398 / 1,131 | 71% / 65% | 386 / 607 / 11,128 | 97% / 95% |
| DeepSeek V4.1 Flash 1017 | 334 / 398 / 1,131 | 71% / 65% | 386 / 607 / 11,128 | 97% / 95% |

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
| DeepSeek V4 Pro 0813 | 92.0 / 92.0 / 87.3 | 83.3 / 87.3 / 90.7 | 89.0 / 89.0 / 82.6 | 77.5 / 83.8 / 87.4 | 94.2 / 93.3 / 82.6 | 87.8 / 92.1 / 89.8 |
| DeepSeek V4.1 Flash 1017 | 92.7 / 93.3 / 87.3 | 83.3 / 89.3 / 90.0 | 90.8 / 90.8 / 82.6 | 77.5 / 85.6 / 88.3 | 94.3 / 94.3 / 82.6 | 88.7 / 95.0 / 89.1 |

| Model, 200,000 tokens | Accuracy | Recall | Precision |
|---|---:|---:|---:|
| Opus 5.5 | 83.3 / 90.6 / 99.0 | 78.7 / 88.0 / 100.0 | 90.8 / 95.7 / 98.7 |
| Sonnet 5.5 | 83.3 / 91.7 / 96.9 | 78.7 / 89.3 / 97.3 | 90.8 / 94.4 / 97.3 |
| Haiku 5.5 | 79.2 / 87.5 / 68.8 | 73.3 / 84.0 / 62.7 | 88.7 / 94.0 / 74.6 |
| GPT-6-Luna | 78.1 / 84.4 / 71.9 | 72.0 / 80.0 / 66.7 | 83.1 / 89.6 / 80.6 |
| DeepSeek V4 Pro 0813 | 83.3 / 91.7 / 87.5 | 78.7 / 89.3 / 84.0 | 89.4 / 94.4 / 86.3 |
| DeepSeek V4.1 Flash 1017 | 83.3 / 89.6 / 86.5 | 78.7 / 86.7 / 84.0 | 89.4 / 91.5 / 85.1 |
| Opus 5.5, Mem0 | 59.4 | 48.0 | 80.0 |
| Sonnet 5.5, Mem0 | 59.4 | 48.0 | 75.0 |
| Haiku 5.5, Mem0 | 58.3 | 46.7 | 77.8 |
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
DeepSeek V4 Pro 0813 and V4.1 Flash 1017 answered the same evidence later.
Mem0 and Mem0g each ran once as shipped and once with a coding extraction prompt, as LEDGER
did for Mem0. The coding prompt was added after the shipped results were
seen; the charts show it.
[Setup and limits](benchmark.md#mem0-and-mem0g)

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
  prompt scored 52.1–65.6% for the six models that answered it (Opus and
  GPT-6-Luna to 200,000 tokens), 16–30 points below LORE 0.62.44 at every size. [Long histories](#long-histories)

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
all of it. Mem0 with the coding prompt stored the same padded histories,
and six models answered from it. [Method, tests and
limits](benchmark.md#long-histories)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../assets/benchmark/long-dark.svg">
  <img src="../assets/benchmark/long.svg" width="960" alt="Line charts of accuracy against history size for Opus 5.5, Sonnet 5.5, Haiku 5.5, GPT-6-Luna, Gemini 4 Neon, Gemini 4 Hydrogen, DeepSeek V4 Pro and DeepSeek V4.1 Flash. With the full history, Haiku falls from 92% to 51% between 10,000 and 400,000 tokens and Luna from 80% to 72% at 200,000; Opus reaches 99% and the DeepSeek models stay at 86 to 91%. LORE 0.62.45 holds the Claude, Gemini and DeepSeek models at 87.5 to 93.8% and GPT-6-Luna at 82 to 88%; LORE 0.62.44 at 73 to 89%. Mem0 scores 62 to 66% at 10,000 tokens and 52 to 54% at 400,000 for the four models that have that size, and 59% at 200,000 for Opus and Luna. The Gemini models have the full history at 10,000 tokens only, GPT-6-Luna up to 200,000.">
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
- **Mem0 trails LORE at every size, and the full history except where that
  degrades.** It scored 62.5–65.6% at 10,000 tokens and 52.1–54.2% at 400,000
  (four models), 16–30 points below LORE 0.62.44 at every size. Against the
  full history the gap is 10–40 points, except for Haiku 5.5 at 400,000 tokens, where the full
  history has fallen to Mem0's level (+1.2 points, interval −11.0 to 13.4), and
  GPT-6-Luna at 200,000 (−12.6, −26.6 to 1.4). Only Mem0's own drop at 400,000
  is outside the noise (−10.7 to −12.6 points, 95% intervals ending at −0.3 to
  −2.9, uncorrected). Every model read the same memories, stored once per size
  after the tests were fixed.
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
| GPT-6-Luna | Mem0, coding prompt | 64.6 | 60.4 | 59.4 | — |
| GPT-6-Luna | Full history | 80.2 | 81.2 | 71.9 | — |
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
