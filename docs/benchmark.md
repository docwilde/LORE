# Benchmark: LORE against the full history

This page describes how the charts in the [benchmark results](benchmark-results.md) were
measured, and what they do not show. The numbers are in
[`benchmark/2026-12-models.json`](benchmark/2026-12-models.json). The
comparison with Mem0 and Mem0g is [below](#mem0-and-mem0g); the run on long
histories is described [at the end](#long-histories). LongMemEval_S, a public
benchmark of recall from chats, has [its own page](benchmark-longmemeval.md).

## Questions

The workloads come from the generator of
[LEDGER](https://arxiv.org/abs/2611.20927), a benchmark for agent memory under
change. Each workload is a series of synthetic coding sessions in which facts
are introduced, updated, contradicted and deleted. Facts appear in user
messages, in commands, and in tool output. Each question asks for the value a
fact held at one point in time. Some questions ask about a fact that was never
stated or was deleted; for those the right answer is "don't know".

The sample holds 300 questions drawn at random from 11 workloads:

- 150 from short histories: 1,100–1,500 tokens of past sessions.
- 150 from long histories: 10,900–14,900 tokens.

Token ranges depend on the model's tokenizer.

## Conditions

Each model answered every question three times, with the same answer prompt:

| Condition | Evidence in the prompt |
|---|---|
| No memory | none |
| LORE 0.62.44 | hits from LORE session search: messages, commands and short tool outputs |
| LORE 0.62.45 | the same from 0.62.45: up to 24 messages and 12 calls, a repeated line once; the Claude and DeepSeek models so far |
| Mem0, Mem0g | Mem0 1.0.11's memories closest to the question; the Claude and DeepSeek models, see [Mem0 and Mem0g](#mem0-and-mem0g) |
| Full history | every earlier session of the workload |

LORE indexed the same transcripts with `lore index`, and its hits were
recorded once and replayed to every model, so all models saw the same
evidence.

## Models

Opus 5.5, Sonnet 5.5 and Haiku 5.5 through Claude Code. GPT-6.2-Sol,
GPT-6.1-Terra and GPT-6-Luna through Codex. Gemini 4 Neon and Gemini 4
Hydrogen through Antigravity. DeepSeek V4 Pro 0813 and V4.1 Flash 1017 through the
DeepSeek API (`deepseek-v4-pro`, `deepseek-flash`), added on 14 December 2026
after the first publication, on the same recorded evidence. All ran at low
reasoning effort with no tools.

GPT-6.1-Terra and GPT-6-Luna stand in for GPT-6.2-Terra and GPT-6.2-Luna,
which a ChatGPT account cannot use.

## Measures

| Measure | Definition |
|---|---|
| Accuracy | right outcomes over all questions; a right outcome is the right value, or "don't know" when no value is known |
| Recall | right values over the questions that have a value |
| Precision | right values over the answers that state a value; every answer except "don't know" counts |
| Memory tokens | input tokens the CLI or API reported for the answer, minus the same model's input with no memory |

The benchmark's scorer judges each answer. A value counts as right only if it
is the current value and no outdated, contradicted or deleted value
appears beside it.

With no memory the input is about 830 tokens through Claude Code, 5,300
through Codex, 4,600–5,100 through Antigravity and 190–220 through the
DeepSeek API, which adds no prompt of its own. Subtracting each model's
no-memory input removes the fixed part from the token counts.

## Results

Per model, LORE against the full history:

- **Memory tokens.** LORE adds 330–530 tokens per question. It saves 70–73% on
  short histories and 96–97% on long ones.
- **Short histories.** LORE's accuracy is equal or higher for every model, by
  0 to 5.3 points. Its precision is higher for every model.
- **Long histories.** The full history is 6.7–12.7 accuracy points ahead.
  LORE's recall is 72–80%, against 82–96%.
- **Wrong values.** On short histories every model stated fewer wrong values
  with LORE. On long histories seven of ten stated more.
- **All 300 questions.** LORE scores 83.0–90.0% and the full history
  85.7–95.7%. With no memory every model scores 27%.
- **LORE 0.62.45**, the Claude and DeepSeek models. On long histories its
  accuracy is 87.3–90.0%, against 82.7–84.7% with 0.62.44 and 90.0–95.3% with
  the full history. On short histories it is within a point of 0.62.44. It
  adds 552 tokens per question on short histories and 831 on long ones, 398
  and 607 by DeepSeek's tokenizer. These questions played no part in its
  design.

Each comparison rests on 150 questions per history length. A difference of a
few points between two bars is within the noise of that sample.

## Limits

- The data is synthetic.
- No history in this run is longer than 15,000 tokens; up to this length the
  full history showed no degradation. [Long histories](#long-histories) pads
  histories to 200,000 tokens.
- LORE 0.62.44 leaves file reads out of session search. That rule was chosen
  on questions that include these 300. On 1,187 new questions Sonnet 5.5
  scored 87.7% with LORE, against 76.7% with LORE 0.62.42, and 89.4% with
  LORE 0.62.45.
- Answers use low reasoning effort. Higher effort was not measured.

## Mem0 and Mem0g

Opus, Sonnet and Haiku 5.5, and after the first publication DeepSeek V4 Pro
and V4.1 Flash, also answered the 300 questions from
[Mem0](https://github.com/mem0ai/mem0) and Mem0g, its graph variant, the
systems of the Mem0 paper ([arXiv 2504.19413](https://arxiv.org/abs/2504.19413)).
The protocol was written down before any Mem0 run; the coding prompt below was
added after. The numbers are in
[`benchmark/2026-12-mem0.json`](benchmark/2026-12-mem0.json). Mem0 on histories
padded to 400,000 tokens is [further down](#mem0-on-padded-histories).

### Setup

| | Mem0 | Mem0g |
|---|---|---|
| Release | mem0ai 1.0.11 | the same, with its Neo4j graph store (Neo4j 5.26) |
| Extraction and updates | gpt-4.1-mini, temperature 0 | the same, also for entities and relations |
| Embeddings | text-embedding-3-small, local Qdrant | the same |
| Writes | one call per session, in order, with the session's date | the same |
| Evidence | the 10 memories closest to the question, each with its date | the same, then its 5 top relations |

Evidence was capped at 2,000 tokens, as for LORE; Mem0's averaged 153–433
memory tokens per question, by each model's tokenizer.
Each system ran twice:

- **As shipped:** Mem0's own extraction prompt, which lists personal facts such
  as preferences, plans and health.
- **Coding prompt:** the same prompt with that list replaced by a definition
  of coding facts, as in LEDGER's second Mem0 configuration. It changes fact
  extraction only; Mem0g's graph extraction keeps Mem0's prompt. It was added
  after the shipped prompt was seen to keep remarks about a fact and drop its
  value.

The answer prompt, models, CLI and effort are those of the other conditions;
none of the 6,000 answers was invalid. One deviation: Mem0 1.0.11 sends
relation names containing `.`, `:` or `,` to Neo4j unescaped, and the write
fails. The adapter replaces those characters with `_`.

### Results

Accuracy, recall, precision and tokens per model are in the
[benchmark results](benchmark-results.md#against-mem0-and-mem0g). Paired counts over all 300
questions: the questions LORE 0.62.45 got right and the other got wrong, then
the reverse.

| Model | Mem0 | Mem0g | Mem0, coding prompt | Mem0g, coding prompt | Full history |
|---|---:|---:|---:|---:|---:|
| Opus 5.5 | 96 / 12 | 90 / 10 | 87 / 15 | 85 / 14 | 14 / 23 |
| Sonnet 5.5 | 99 / 10 | 96 / 10 | 87 / 11 | 88 / 11 | 12 / 21 |
| Haiku 5.5 | 97 / 7 | 94 / 7 | 90 / 12 | 94 / 12 | 20 / 19 |
| DeepSeek V4 Pro 0813 | 99 / 13 | 94 / 11 | 85 / 14 | 89 / 13 | 23 / 21 |
| DeepSeek V4.1 Flash 1017 | 98 / 8 | 96 / 7 | 87 / 10 | 87 / 10 | 26 / 18 |

Against every Mem0 configuration p < 10⁻¹² (two-sided sign test); against the
full history p ≥ 0.16. Between the Mem0 configurations no difference survives
a correction for the 20 tests: the graph changes at most 10 answers either way
(p > 0.28), and the coding prompt gains 4–5 points on Mem0 (p = 0.04–0.10,
uncorrected) and 2–4 on Mem0g (p ≥ 0.11).

Right answers by question type, Sonnet 5.5:

| Question | Questions | LORE 0.62.45 | Mem0 | Mem0, coding prompt | Mem0g, coding prompt | Full history |
|---|---:|---:|---:|---:|---:|---:|
| Current value | 70 | 61 | 47 | 56 | 58 | 67 |
| Value after an update | 54 | 50 | 32 | 37 | 37 | 52 |
| Value before a change | 54 | 45 | 5 | 4 | 4 | 51 |
| A wrong value nearby | 42 | 38 | 21 | 23 | 21 | 33 |
| After a deletion | 13 | 13 | 13 | 12 | 12 | 13 |
| No value: "don't know" | 67 | 67 | 67 | 66 | 65 | 67 |

- **Values before a change.** Mem0's update step rewrites a memory when its
  fact changes, so the earlier value is gone. LEDGER reports the same.
- **Other misses** split about evenly between a wrong value and a false
  "don't know". In the false "don't know" cases the value is not among the 10
  memories returned, which often hold remarks about the fact without its
  value.
- **Questions without a value** score near 100% for every system: 80 of the
  300 questions reward "don't know", so accuracy has a floor that recall does
  not.

### Cost

Storing a session costs Mem0 2.02 model calls as shipped and 2.17 with the
coding prompt, and Mem0g 6.62 and 6.85, over the workloads' 528 sessions. The
replay writes a session in two parts when a question checkpoint falls inside
it, which adds a little. At $0.40 and $1.60 per million input and output
tokens for gpt-4.1-mini and $0.02 for text-embedding-3-small, that is
$1.60–1.75 per 1,000 sessions for Mem0 and $3.09–3.25 for Mem0g. Mem0g also
calls the model once per question to find the entities in it. All four
configurations, storing and answering, cost $5.18.

LORE's evidence here is session search over `lore index`, which calls no
model. LORE's background review, which writes beliefs and memory proposals,
does call one; it was not part of this run.

### Limits of this comparison

- One release, Mem0 1.0.11, and one extraction model, gpt-4.1-mini. Later
  releases and stronger models were not measured.
- Mem0 returned 10 memories; more were not tried. Its evidence stayed far
  under the 2,000-token cap, so the cap did not bind.
- The coding prompt was chosen after the shipped results were seen.
- The data is synthetic, and half the questions test a change of value, where
  Mem0's in-place updates lose information by design.

## Long histories

A second run asked whether the full history loses accuracy as it grows to
200,000 tokens while LORE holds, so that LORE overtakes it. Its hypotheses,
tests and sample were written down before any answer was produced. Two
additions came after the tests and are descriptive: a 400,000-token size,
[LORE 0.62.45](#lore-06245), whose change was designed from this run's
misses, three more models (Opus 5.5, DeepSeek V4 Pro and DeepSeek V4.1
Flash), the Gemini models' answers above 10,000 tokens without the full
history, and [Mem0](#mem0-on-padded-histories) for six models. The
numbers are in
[`benchmark/2026-12-long-context.json`](benchmark/2026-12-long-context.json).

### Questions and padding

- **Workloads.** Seven new workloads from the LEDGER generator, 21 user
  histories, none used in the run above. Only questions at the last
  checkpoint are asked, so every question sees the whole history.
- **Padding.** Filler events are added to each history until it holds 10,000,
  100,000, 200,000 or 400,000 tokens (o200k). Facts, changes and questions stay the
  same, and the generator's consistency checks pass at every size. A smaller
  size's filler is a subset of a larger size's.
- **Filler.** Python standard-library files shown as file reads (61% of filler
  tokens), command output (25%), edits (9%) and short messages. It states no
  value any question could have. About 4% of items are near misses: a fact's
  label without its value, or a value for a service the user does not own.
- **Sample.** The two larger sizes ask 5 questions per history (105), drawn
  once and stratified by question type. Every comparison uses these questions
  at every size, minus the 9 asked after a deletion: 96 questions. The
  benchmark removes deleted events from the full history while LORE keeps
  them, which favours the full history at any size.

### Conditions and models

| Condition | Evidence in the prompt |
|---|---|
| No memory | none |
| LORE 0.62.44 | matching beliefs and session hits from `lore ask`, at most 2,000 tokens |
| LORE 0.62.45 | the same, with up to 24 message and 12 call hits and a repeated line once |
| Mem0 | the 10 memories closest to the question from Mem0 with the coding prompt; Opus, Sonnet, Haiku, GPT-6-Luna and the DeepSeek models, see [below](#mem0-on-padded-histories) |
| Full history | the whole padded history, oldest first, where it fits the CLI's input |

LORE indexed and reviewed each padded history once per size, with Haiku 5.5
reviewing and Sonnet 5.5 consolidating, and every model read the same
evidence. No one approved LORE's memory proposals, so they stayed pending and
the evidence held no memory entries. The prompt gives the date, the question,
then the evidence, as in the run above.

Opus, Sonnet and Haiku 5.5 answered through Claude Code 2.1.346, GPT-6-Luna
through Codex 0.177.4, Gemini 4 Neon and Hydrogen through Antigravity (agy
1.5.30), and DeepSeek V4 Pro (DeepSeek-V4-Pro-0813) and V4.1 Flash
(DeepSeek-V4.1-Flash-1017) through the DeepSeek API, all at low reasoning
effort with no tools. The DeepSeek API returns only the alias, not the
snapshot, so the versions rest on timing, not on a field in each answer:
`deepseek-flash` served DeepSeek-V4.1-Flash-1017, the release that
DeepSeek-V4.1-Flash-1214 replaced, and `deepseek-v4-pro` served
DeepSeek-V4-Pro-0813, its newest. Every DeepSeek answer was written
between 13 December 2026 22:22 UTC and 14 December 04:04 UTC. DeepSeek uploaded
the 1214 weights at 06:05 UTC and released it at 11:39 UTC that day, after
which `deepseek-flash` serves it; this benchmark did not use it. Opus 5.5 has answered up to 200,000 tokens so
far. Sonnet, Haiku and GPT-6-Luna gave 1,263 answers each; no model's answer
was invalid or lost to an infrastructure failure. Each
answer's reported input was checked against the prompt's size; none fell
short, so no prompt was cut or compacted. The 400,000-token answers passed the
same check. Two full histories were not sent. The 400,000-token history is
about 416,000 of GPT-6-Luna's tokens, over its 272,000-token context window;
Codex already refuses the 1.34-million-character prompt. Antigravity cuts a
message above about 190 KB and answers the rest, so the Gemini models' full
history was sent at 10,000 tokens only. At those sizes
the models answered the other conditions; no answer was invalid.

### Tests

Each user history is one cluster. Per history, the paired difference is
averaged over its questions and the three models; intervals are t-intervals
over the 21 history means. H1 and H3 are two-sided, H2 is tested against an
8-point margin with a 90% interval, and Holm's method corrects for the three.

| Hypothesis | Estimate, points | Interval | p, Holm | Holds |
|---|---:|---|---:|---|
| H1: the full history is less accurate at 200,000 than at 10,000 tokens | −10.3 | 95%: −14.5 to −6.1 | 0.0001 | yes |
| H2: LORE loses less than 8 points from 10,000 to 200,000 tokens | −4.5 | 90%: −9.9 to 0.8 | 0.28 | no |
| H3: LORE's lead over the full history grows from 10,000 to 200,000 tokens | +5.8 | 95%: −3.6 to 15.2 | 0.28 | no |

Estimates weight the 21 histories equally, so they can differ by a few points
from the difference of two accuracies in the README table.

Per model, 95% intervals, not corrected:

| Model | Full history, 200,000 − 10,000 | LORE, 200,000 − 10,000 | LORE − full history at 200,000 | Change in LORE − full history |
|---|---|---|---|---|
| Sonnet 5.5 | +1.0 (−1.0 to 2.9) | −3.8 (−8.9 to 1.3) | −13.1 (−21.2 to −5.0) | −4.8 (−10.8 to 1.3) |
| Haiku 5.5 | −23.1 (−31.6 to −14.6) | −6.0 (−13.5 to 1.6) | +10.5 (−3.6 to 24.5) | +17.1 (5.2 to 29.1) |
| GPT-6-Luna | −8.8 (−19.0 to 1.4) | −3.8 (−12.6 to 5.0) | +6.7 (−6.6 to 20.0) | +5.0 (−11.6 to 21.6) |

Sensitivity analyses, also fixed before the run:

- **Without runtime and test-command questions** (67 left), since Python code
  and command output could hint at those values: H1 holds (−8.0, 95% interval
  −13.2 to −2.9); H2 and H3 do not.
- **Per-question bootstrap** instead of history clusters: H1 holds (−10.1,
  −14.6 to −5.6); H2 (−4.9, 90% interval −9.4 to −0.3) and H3 (+5.2, −2.1 to
  12.5) do not.
- **Infrastructure failures dropped:** there were none, so nothing changes.

Correction, 13 December 2026: the first version of this section grouped 32 of
the 96 questions under the wrong user history, because question ids repeat
across workloads. Accuracies were not affected. With the right grouping, H2's
interval no longer stays inside its margin, and Haiku's lead with LORE at
200,000 tokens is within noise.

### Why LORE loses points

An analysis after the run traced every answer Sonnet 5.5 gave with LORE.

- **Retrieval, not reading.** With the right value in its evidence, Sonnet
  answered right in 63 of 64, 58 of 60 and 59 of 61 questions at the three
  sizes. Without it, every answer was wrong. Haiku and GPT-6-Luna failed every
  question Sonnet failed with LORE at 100,000 tokens.
- **Filler crowds the hit list.** `lore ask` in 0.62.44 returns at most 12
  message hits and 6 tool hits. Filler's share of those hits grows from 23% at 10,000 tokens
  to 59% at 200,000. Each of the 6 questions lost at 100,000 tokens and 5 at
  200,000 lost the hit that carried its value, mostly to repeated generic lines
  that share one word with the question ("what did that change?").
- **The gap at 10,000 tokens** comes from 4 values that appear only inside
  files the agent read, whose content `lore ask` does not return, and 6
  statements worded so differently from the question that search never
  returns them.
- **The budget never binds.** LORE's evidence never exceeded 880 tokens.

### LORE 0.62.45

The analysis above led to one change in `lore ask`: it takes up to 24 message
hits and 12 call hits, and a snippet repeated across sessions fills one slot.
Belief matches stay at 12. Because the change came from these questions, its
results here are exploratory; run 2's confirmation questions test it.

Run 3, accuracy points against LORE 0.62.44 on the 96 questions, 95% intervals:

| Model | 10,000 | 100,000 | 200,000 | 400,000 |
|---|---|---|---|---|
| Opus 5.5 | +4.3 (−1.5 to 10.1) | +7.1 (1.6 to 12.7) | +7.1 (0.9 to 13.4) | — |
| Sonnet 5.5 | +2.4 (−4.3 to 9.1) | +7.4 (1.0 to 13.8) | +8.1 (1.1 to 15.1) | +10.2 (4.4 to 16.1) |
| Haiku 5.5 | +6.2 (0.0 to 12.3) | +9.3 (2.8 to 15.8) | +8.1 (0.3 to 15.9) | +11.4 (3.6 to 19.2) |
| GPT-6-Luna | +5.0 (−1.9 to 11.9) | +8.3 (2.6 to 14.1) | +6.0 (−0.8 to 12.7) | +9.5 (2.3 to 16.7) |
| Gemini 4 Neon | +4.0 (−0.8 to 8.9) | +9.0 (2.7 to 15.4) | +9.0 (2.7 to 15.4) | +10.2 (4.4 to 16.1) |
| Gemini 4 Hydrogen | +4.0 (−0.8 to 8.9) | +9.3 (3.5 to 15.1) | +9.0 (2.7 to 15.4) | +10.2 (4.4 to 16.1) |
| DeepSeek V4 Pro 0813 | +3.1 (−2.3 to 8.5) | +7.1 (1.6 to 12.7) | +8.1 (1.8 to 14.4) | +9.3 (3.5 to 15.1) |
| DeepSeek V4.1 Flash 1017 | +5.2 (0.0 to 10.5) | +7.1 (1.6 to 12.7) | +6.0 (−1.6 to 13.5) | +9.0 (2.3 to 15.8) |

Against the full history at 400,000 tokens, LORE 0.62.45 is 2.4 points behind
for Sonnet 5.5 (−8.4 to 3.7), 40.0 points ahead for Haiku 5.5 (27.4 to 52.6),
and 0.7 and 4.3 points ahead for DeepSeek V4 Pro (−7.1 to 8.5) and V4.1 Flash
(−4.4 to 13.0), with 1,220 tokens of evidence against 398,606. Opus 5.5 trails
the full history by 9.3 points at 100,000 tokens (−15.1 to −3.5) and 7.9 at
200,000 (−15.0 to −0.7). With Haiku 5.5, LORE 0.62.45 leads it by 18.6 points
at 200,000 (7.7 to 29.4), where 0.62.44's lead is within noise. GPT-6-Luna
leads its full history by 6.7 (−0.9 to 14.2), 3.1 (−4.6 to 10.8) and 12.6
points (0.2 to 25.0, borderline and uncorrected) at 10,000, 100,000 and
200,000 tokens. At 10,000 tokens Gemini 4 Neon trails its full history by 5.5
points (−10.9 to 0.0) and Hydrogen by 1.7 (−9.4 to 6.1), both within noise.

At 200,000 tokens LORE 0.62.45's precision is 89.6–95.7% for the six models
with a full history there, against 74.6% with the full history for Haiku 5.5,
80.6% for GPT-6-Luna and 85.1–98.7% for the other four, and 97.1–98.6% for the
Gemini models; precision differences were not tested. Accuracy, recall and precision
per size and condition are in the `quality` field of
[`benchmark/2026-12-long-context.json`](benchmark/2026-12-long-context.json).

Confirmation: Sonnet 5.5 on the 1,187 questions of run 2's confirmation
workloads, histories up to 15,000 tokens, paired with its 0.62.44 answers. The
rule was fixed before these answers were read: no loss on all questions or on
values the user stated, and no rise in wrong answers, each at p < 0.05.

| Questions | LORE 0.62.45 | LORE 0.62.44 | Gained / lost | p |
|---|---:|---:|---|---:|
| All (1,187) | 89.4% | 87.7% | 40 / 20 | 0.013 |
| Value stated by the user (608) | 97.9% | 93.8% | 30 / 5 | 0.00002 |
| Value from a command (82) | 75.6% | 79.3% | 2 / 5 | 0.45 |
| Value only in tool output (158) | 45.6% | 46.2% | 5 / 6 | 1 |
| Long histories (329) | 85.1% | 80.9% | 20 / 6 | 0.009 |
| Wrong answers | 57 | 50 | 24 / 17 | 0.35 |

Evidence grows from about 340 to 460 tokens on these histories, and from 640
to 1,250 on the padded ones.

Tried and not shipped:

- **File contents.** With 0.62.45's search and short file reads indexed, the
  right value reached the evidence for 3 more of 75 questions, but Haiku 5.5
  scored 3–7 points lower at every size. On the confirmation questions wrong
  answers rose from 57 to 103 and 30 user-stated values were lost (p < 0.001).
  File reads stay out of search.
- **Related beliefs** from the belief graph: see the limits below.

### Mem0 on padded histories

Added after the tests were fixed, and descriptive: on 14 December 2026 for the
DeepSeek models and on 19 December 2026 for Opus, Sonnet and Haiku 5.5 and
GPT-6-Luna. Mem0 1.0.11 with the coding prompt of the [comparison
above](#mem0-and-mem0g) stored each padded history once per size:
gpt-4.1-mini extracted the facts and text-embedding-3-small embedded them.
Every session message went in, the filler as user messages marked `[document]`,
as documents are in that comparison. Each model answered from the 10 memories
closest to the question, so all read the same memories. The runner calls the
installed `claude` and `codex` and records no version per answer; by their
install dates the 19 December answers came from Claude Code 2.1.353 and Codex
0.179.0, not the 2.1.346 and 0.177.4 named above. Opus and GPT-6-Luna stop at
200,000 tokens in the tables: Opus answered the 400,000-token memories too, but
its other conditions end at 200,000, so the analysis leaves them out, and
Luna's 400,000-token answers have not been run. GPT-6.1-Terra and GPT-6.2-Sol
have answered the 10,000- and 100,000-token memories so far and are not
reported, as they have no padded-history conditions to compare with. Every
answer in the data is valid and none was lost to an infrastructure failure;
one Sonnet 5.5 prompt at 200,000 tokens returned text after its JSON on 19
attempts over seven passes before it returned a valid reply. Mem0g and Mem0's
shipped prompt were not run on these histories.

| Model | Measure | 10,000 | 100,000 | 200,000 | 400,000 |
|---|---|---:|---:|---:|---:|
| Opus 5.5 | Accuracy | 63.5 | 61.5 | 59.4 | — |
| Opus 5.5 | Recall | 56.0 | 50.7 | 48.0 | — |
| Opus 5.5 | Precision | 85.7 | 84.4 | 80.0 | — |
| Sonnet 5.5 | Accuracy | 65.6 | 62.5 | 59.4 | 53.1 |
| Sonnet 5.5 | Recall | 57.3 | 52.0 | 48.0 | 41.3 |
| Sonnet 5.5 | Precision | 81.1 | 79.6 | 75.0 | 67.4 |
| Haiku 5.5 | Accuracy | 62.5 | 60.4 | 58.3 | 52.1 |
| Haiku 5.5 | Recall | 53.3 | 49.3 | 46.7 | 41.3 |
| Haiku 5.5 | Precision | 83.3 | 82.2 | 77.8 | 67.4 |
| GPT-6-Luna | Accuracy | 64.6 | 60.4 | 59.4 | — |
| GPT-6-Luna | Recall | 54.7 | 49.3 | 48.0 | — |
| GPT-6-Luna | Precision | 83.7 | 82.2 | 78.3 | — |
| DeepSeek V4 Pro 0813 | Accuracy | 65.6 | 61.5 | 58.3 | 54.2 |
| DeepSeek V4 Pro 0813 | Recall | 56.0 | 50.7 | 46.7 | 42.7 |
| DeepSeek V4 Pro 0813 | Precision | 85.7 | 80.9 | 77.8 | 71.1 |
| DeepSeek V4.1 Flash 1017 | Accuracy | 63.5 | 63.5 | 58.3 | 53.1 |
| DeepSeek V4.1 Flash 1017 | Recall | 54.7 | 53.3 | 46.7 | 41.3 |
| DeepSeek V4.1 Flash 1017 | Precision | 83.7 | 83.3 | 76.1 | 67.4 |
| Every model | Mem0 evidence, tokens | 177 | 184 | 185 | 187 |

Mem0 against the other conditions, accuracy points with 95% intervals, the 21
histories weighted equally:

| Model | Against | 10,000 | 100,000 | 200,000 | 400,000 |
|---|---|---|---|---|---|
| Opus 5.5 | LORE 0.62.44 | −22.1 (−33.1 to −11.2) | −21.0 (−32.6 to −9.3) | −24.0 (−36.1 to −12.0) | — |
| Opus 5.5 | LORE 0.62.45 | −26.4 (−36.4 to −16.4) | −28.1 (−37.3 to −18.9) | −31.2 (−39.9 to −22.4) | — |
| Opus 5.5 | Full history | −30.7 (−40.6 to −20.8) | −37.4 (−44.0 to −30.8) | −39.0 (−48.7 to −29.4) | — |
| Opus 5.5 | Mem0 at 10,000 | — | −1.9 (−12.1 to 8.3) | −3.8 (−13.1 to 5.4) | — |
| Sonnet 5.5 | LORE 0.62.44 | −21.9 (−31.8 to −12.0) | −20.0 (−30.7 to −9.3) | −23.8 (−36.0 to −11.6) | −27.6 (−40.1 to −15.1) |
| Sonnet 5.5 | LORE 0.62.45 | −24.3 (−33.2 to −15.4) | −27.4 (−35.6 to −19.2) | −31.9 (−40.9 to −22.9) | −37.9 (−47.0 to −28.7) |
| Sonnet 5.5 | Full history | −30.2 (−38.0 to −22.5) | −34.3 (−40.9 to −27.7) | −36.9 (−45.6 to −28.3) | −40.2 (−47.2 to −33.2) |
| Sonnet 5.5 | Mem0 at 10,000 | — | −3.1 (−10.8 to 4.6) | −5.7 (−13.2 to 1.7) | −12.6 (−22.4 to −2.9) |
| Haiku 5.5 | LORE 0.62.44 | −22.9 (−34.1 to −11.6) | −21.0 (−30.2 to −11.7) | −21.0 (−33.1 to −8.8) | −27.4 (−40.4 to −14.4) |
| Haiku 5.5 | LORE 0.62.45 | −29.0 (−37.9 to −20.2) | −30.2 (−36.9 to −23.6) | −29.0 (−38.5 to −19.6) | −38.8 (−47.3 to −30.3) |
| Haiku 5.5 | Full history | −29.5 (−38.0 to −21.0) | −24.3 (−31.0 to −17.5) | −10.5 (−18.7 to −2.2) | 1.2 (−11.0 to 13.4) |
| Haiku 5.5 | Mem0 at 10,000 | — | −2.1 (−10.1 to 5.9) | −4.0 (−11.3 to 3.2) | −11.0 (−21.6 to −0.3) |
| GPT-6-Luna | LORE 0.62.44 | −18.1 (−28.0 to −8.2) | −16.0 (−27.6 to −4.3) | −19.3 (−31.5 to −7.1) | — |
| GPT-6-Luna | LORE 0.62.45 | −23.1 (−31.6 to −14.6) | −24.3 (−33.4 to −15.2) | −25.2 (−35.9 to −14.6) | — |
| GPT-6-Luna | Full history | −16.4 (−25.4 to −7.5) | −21.2 (−31.1 to −11.3) | −12.6 (−26.6 to 1.4) | — |
| GPT-6-Luna | Mem0 at 10,000 | — | −4.0 (−10.7 to 2.7) | −5.0 (−11.9 to 1.9) | — |
| DeepSeek V4 Pro 0813 | LORE 0.62.44 | −21.9 (−31.4 to −12.4) | −21.0 (−31.1 to −10.8) | −25.0 (−37.5 to −12.5) | −28.6 (−41.7 to −15.4) |
| DeepSeek V4 Pro 0813 | LORE 0.62.45 | −25.0 (−32.2 to −17.8) | −28.1 (−35.3 to −20.9) | −33.1 (−41.7 to −24.4) | −37.9 (−47.4 to −28.3) |
| DeepSeek V4 Pro 0813 | Full history | −23.3 (−30.8 to −15.9) | −29.5 (−36.4 to −22.6) | −29.5 (−39.2 to −19.9) | −37.1 (−46.6 to −27.7) |
| DeepSeek V4 Pro 0813 | Mem0 at 10,000 | — | −4.0 (−10.7 to 2.7) | −6.9 (−14.6 to 0.8) | −11.7 (−22.3 to −1.1) |
| DeepSeek V4.1 Flash 1017 | LORE 0.62.44 | −22.9 (−32.9 to −12.8) | −19.0 (−28.8 to −9.3) | −25.0 (−37.5 to −12.5) | −29.5 (−42.1 to −17.0) |
| DeepSeek V4.1 Flash 1017 | LORE 0.62.45 | −28.1 (−35.9 to −20.3) | −26.2 (−34.3 to −18.1) | −31.0 (−39.8 to −22.1) | −38.6 (−46.6 to −30.6) |
| DeepSeek V4.1 Flash 1017 | Full history | −27.6 (−36.1 to −19.2) | −26.7 (−34.5 to −18.8) | −28.6 (−39.4 to −17.7) | −34.3 (−44.8 to −23.8) |
| DeepSeek V4.1 Flash 1017 | Mem0 at 10,000 | — | −0.2 (−8.8 to 8.3) | −5.0 (−11.9 to 1.9) | −10.7 (−21.0 to −0.5) |
{"R1": {"lore": 489, "full": 9651, "ask24d": 745, "ask24dreads": 915, "loreapproved": 639, "loreapprovednomem": 500, "mem0c": 177}, "R3": {"lore": 611, "full": 99229, "ask24d": 1200, "ask24dreads": 1186, "loreapproved": 879, "loreapprovednomem": 617, "mem0c": 184}, "R4": {"lore": 641, "full": 199372

- **Every gap to LORE is outside the noise, and so is every gap to the full
  history except two:** Haiku 5.5 at 400,000 tokens, where its full history has
  fallen to Mem0's level (+1.2, −11.0 to 13.4), and GPT-6-Luna at 200,000
  tokens (−12.6, −26.6 to 1.4). LORE 0.62.44, whose search these questions did
  not shape, leads Mem0 by 16–30 points at every size.
- **Mem0's own drop is small next to those gaps.** Only 400,000 tokens differs
  from 10,000 outside the noise, uncorrected, for the four models that have it
  (−10.7 to −12.6 points). By a plain text match, the memories Mem0 returned
  contained the expected value for 45, 46, 44 and 37 of the 75 questions that
  have one, and the answers stated a wrong value 7–10 times at 10,000 tokens
  and 13–15 times at 400,000.
- **Storing grows with the filler.** Mem0 made 712–754 model calls for the
  336 sessions at every size, but its extraction read 1.0 million input tokens
  at 10,000 and 9.1 million at 400,000. Storing the 21 histories cost $0.56,
  $1.39, $2.28 and $4.01 at gpt-4.1-mini prices.

Each size was stored once, and Mem0's extraction is not deterministic, so a
difference between sizes mixes the size with the run.

### Limits of this run

- The question comes before the history. With the full history the model
  reads up to 200,000 tokens between the question and its answer, which
  favours LORE more as the history grows. This was recorded when the layout
  was chosen, to keep the prompt of the run above.
- The filler is library code and templated output, less related to the facts
  than a real project's files.
- LORE answered without approved memory. Its belief graph's related beliefs,
  which the benchmark's evidence format leaves out, were measured separately
  for Haiku 5.5 and GPT-6-Luna: no accuracy changed by more than 2.1 points,
  and no related belief held a missing value.
- Sizes are o200k tokens. Claude models read about 1.5 times as many: Sonnet
  5.5's 200,000-token prompts are about 305,000 of its own tokens. DeepSeek
  reads about 1.06 times as many.
- The tests above pool Sonnet 5.5, Haiku 5.5 and GPT-6-Luna, as fixed before
  the run; the models added later are descriptive. GPT-6.2-Sol answers up to
  100,000 tokens and is still running. Gemini 4 Neon and Hydrogen were planned
  at 10,000 and 30,000 tokens, outside the pooled tests, because Antigravity
  cuts messages above about 190 KB without an error; the 30,000-token run is
  not finished, and their answers above it have no full history. GPT-6-Luna
  has the full history up to 200,000 tokens; at 400,000 it is over Luna's
  272,000-token context window.
- With 96 questions, a single model's difference under about 12 points is
  within noise.
- The data is synthetic; answers use low reasoning effort; LORE reviewed each
  history once per size, and reviews are not deterministic.

## LongMemEval

LORE also answered the 500 questions of LongMemEval_S, a public benchmark of
recall from chats with an assistant: LORE 0.62.53 with six models, from one
`lore ask` and with the model running `lore` itself, against each model's full
history, and earlier LORE 0.62.50 with seven models against no memory and the
full history; Mem0 ran on part of the questions in both. The method, results and limits are on
[their own page](benchmark-longmemeval.md).
