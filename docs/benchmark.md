# Benchmark: LORE against the full history

This page describes how the charts in the [README](../README.md#benchmark) were
measured, and what they do not show. The numbers are in
[`benchmark/2026-12-models.json`](benchmark/2026-12-models.json).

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
- No history is longer than 15,000 tokens. That is too short to show
  long-context degradation of the full history; up to this length none
  appeared.
- LORE 0.62.44 leaves file reads out of session search. That rule was chosen
  on questions that include these 300. On 1,187 new questions Sonnet 5.5
  scored 87.7% with LORE, against 76.7% with LORE 0.62.42.
- Answers use low reasoning effort. Higher effort was not measured.
