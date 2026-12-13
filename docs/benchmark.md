# Benchmark: LORE against the full history

This page describes how the charts in the [README](../README.md#benchmark) were
measured, and what they do not show. The numbers are in
[`benchmark/2026-12-models.json`](benchmark/2026-12-models.json); the run on
long histories is described [at the end](#long-histories).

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
| Full history | every earlier session of the workload |

LORE indexed the same transcripts with `lore index`, and its hits were
recorded once and replayed to every model, so all models saw the same
evidence.

## Models

Opus 5.5, Sonnet 5.5 and Haiku 5.5 through Claude Code. GPT-6.2-Sol,
GPT-6.1-Terra and GPT-6-Luna through Codex. Gemini 4 Neon and Gemini 4
Hydrogen through Antigravity. All ran at low reasoning effort with no tools.

GPT-6.1-Terra and GPT-6-Luna stand in for GPT-6.2-Terra and GPT-6.2-Luna,
which a ChatGPT account cannot use.

## Measures

| Measure | Definition |
|---|---|
| Accuracy | right outcomes over all questions; a right outcome is the right value, or "don't know" when no value is known |
| Recall | right values over the questions that have a value |
| Precision | right values over the answers that state a value; every answer except "don't know" counts |
| Memory tokens | input tokens the CLI reported for the answer, minus the same model's input with no memory |

The benchmark's scorer judges each answer. A value counts as right only if it
is the current value and no outdated, contradicted or deleted value
appears beside it.

Each CLI adds its own fixed prompt: about 830 tokens for Claude Code, 5,300
for Codex and 4,600–5,100 for Antigravity. Subtracting each model's no-memory
input removes that prompt from the token counts.

## Results

Per model, LORE against the full history:

- **Memory tokens.** LORE adds 330–530 tokens per question. It saves 70–73% on
  short histories and 96–97% on long ones.
- **Short histories.** LORE's accuracy is equal or higher for every model, by
  0 to 4.7 points. Its precision is higher for every model.
- **Long histories.** The full history is 7.3–12.7 accuracy points ahead.
  LORE's recall is 72–80%, against 82–96%.
- **Wrong values.** On short histories every model stated fewer wrong values
  with LORE. On long histories six of eight stated more.
- **All 300 questions.** LORE scores 83.0–90.0% and the full history
  85.7–95.7%. With no memory every model scores 27%.

Each comparison rests on 150 questions per history length. A difference of a
few points between two bars is within the noise of that sample.

## Limits

- The data is synthetic.
- No history in this run is longer than 15,000 tokens; up to this length the
  full history showed no degradation. [Long histories](#long-histories) pads
  histories to 200,000 tokens.
- LORE 0.62.44 leaves file reads out of session search. That rule was chosen
  on questions that include these 300. On 1,187 new questions Sonnet 5.5
  scored 87.7% with LORE, against 76.7% with LORE 0.62.42.
- Answers use low reasoning effort. Higher effort was not measured.

## Long histories

A second run asked whether the full history loses accuracy as it grows to
200,000 tokens while LORE holds, so that LORE overtakes it. Its hypotheses,
tests and sample were written down before any answer was produced. The numbers
are in [`benchmark/2026-12-long-context.json`](benchmark/2026-12-long-context.json).

### Questions and padding

- **Workloads.** Seven new workloads from the LEDGER generator, 21 user
  histories, none used in the run above. Only questions at the last
  checkpoint are asked, so every question sees the whole history.
- **Padding.** Filler events are added to each history until it holds 10,000,
  100,000 or 200,000 tokens (o200k). Facts, changes and questions stay the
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
| LORE 0.62.44 | curated memory, matching beliefs and session hits from `lore ask`, at most 2,000 tokens |
| Full history | the whole padded history, oldest first |

LORE indexed and reviewed each padded history once per size, with Haiku 5.5
reviewing and Sonnet 5.5 consolidating, and every model read the same
evidence. The prompt gives the date, the question, then the evidence, as in
the run above.

Sonnet 5.5 and Haiku 5.5 answered through Claude Code 2.1.346, GPT-6-Luna
through Codex 0.177.4, at low reasoning effort with no tools. Each model gave
1,263 answers, none invalid and none lost to an infrastructure failure. Each
answer's reported input was checked against the prompt's size; none fell
short, so no prompt was cut or compacted.

### Tests

Each user history is one cluster. Per history, the paired difference is
averaged over its questions and the three models; intervals are t-intervals
over the 21 history means. H1 and H3 are two-sided, H2 is tested against an
8-point margin with a 90% interval, and Holm's method corrects for the three.

| Hypothesis | Estimate, points | Interval | p, Holm | Holds |
|---|---:|---|---:|---|
| H1: the full history is less accurate at 200,000 than at 10,000 tokens | −10.5 | 95%: −15.2 to −5.8 | 0.0004 | yes |
| H2: LORE loses less than 8 points from 10,000 to 200,000 tokens | −2.4 | 90%: −7.5 to 2.8 | 0.075 | no |
| H3: LORE's lead over the full history grows from 10,000 to 200,000 tokens | +8.1 | 95%: −0.8 to 17.0 | 0.075 | no |

H2's interval alone stays inside the margin; after correction for three tests
it does not. Estimates weight the 21 histories equally, so they can differ by
a few points from the difference of two accuracies in the README table.

Per model, 95% intervals, not corrected:

| Model | Full history, 200,000 − 10,000 | LORE, 200,000 − 10,000 | LORE − full history at 200,000 |
|---|---|---|---|
| Sonnet 5.5 | +1.0 (−1.0 to 2.9) | −3.0 (−7.5 to 1.6) | −13.7 (−22.0 to −5.3) |
| Haiku 5.5 | −22.6 (−29.3 to −15.8) | −3.9 (−11.3 to 3.4) | +10.8 (1.1 to 20.5) |
| GPT-6-Luna | −9.9 (−23.2 to 3.5) | −0.2 (−9.7 to 9.3) | +10.5 (−4.3 to 25.2) |

Sensitivity analyses, also fixed before the run:

- **Without runtime and test-command questions** (67 left), since Python code
  and command output could hint at those values: H1 holds (−9.1, 95% interval
  −15.0 to −3.2); H2 and H3 do not.
- **Per-question bootstrap** instead of history clusters: H1 holds (−10.1,
  −14.6 to −5.6); H2 (−4.9, 90% interval −9.4 to −0.3) and H3 (+5.2, −1.7 to
  12.5) do not.
- **Infrastructure failures dropped:** there were none, so nothing changes.

### Limits of this run

- The question comes before the history. With the full history the model
  reads up to 200,000 tokens between the question and its answer, which
  favours LORE more as the history grows. This was recorded when the layout
  was chosen, to keep the prompt of the run above.
- The filler is library code and templated output, less related to the facts
  than a real project's files.
- Sizes are o200k tokens. Claude models read about 1.5 times as many: Sonnet
  5.5's 200,000-token prompts are about 305,000 of its own tokens.
- Three models. GPT-6.2-Sol answers up to 100,000 tokens and is still running.
  Gemini 4 Neon and Hydrogen answer up to 30,000 tokens, because Antigravity
  cuts messages above about 190 KB without an error.
- With 96 questions, a single model's difference under about 12 points is
  within noise.
- The data is synthetic; answers use low reasoning effort; LORE reviewed each
  history once per size, and reviews are not deterministic.
