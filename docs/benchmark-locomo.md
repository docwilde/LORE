# Benchmark: LoCoMo, 2 of 10 conversations

[LoCoMo](https://arxiv.org/abs/2402.17753) (Maharana et al., ACL 2024) asks
questions about very long conversations between two people: each of its 10
conversations runs over 19–32 sessions spread across months. This page
reports a run on **2 of LoCoMo's 10 conversations, 233 questions**: the first
two by sample id (conv-26 and conv-30), all their questions of categories 1–4
(multi-hop, temporal, open-domain, single-hop), without the adversarial
category 5. It is **not a LoCoMo score**. A run on all 10 conversations is
under way and will replace these numbers.

Six models answered every question five ways, on 24 December 2026, with LORE
0.62.53: from one `lore ask` (one-shot), by running `lore search`,
`lore session` and `lore ask` themselves (multi-turn), with the full
conversation (full history), and with Mem0 1.0.11 at 10 and at 30 memories
per speaker. The numbers, and every verdict by question id, are in
[`benchmark/2026-12-locomo.json`](benchmark/2026-12-locomo.json).

LoCoMo is published under CC BY-NC 4.0; this page and the data file reproduce
no text from it. See the [limits](#limits).

## Results

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../assets/benchmark/locomo-0.62.53-dark.svg">
  <img src="../assets/benchmark/locomo-0.62.53.svg" width="900" alt="Bar chart of accuracy on 233 questions from 2 of LoCoMo's 10 conversations for six models: Mem0 at 30 memories per speaker 54.5 to 70.8%, LORE 0.62.53 one-shot 67.0 to 81.5%, multi-turn 82.4 to 97.4%, full history 70.0 to 97.0%.">
</picture>

- **Multi-turn LORE scores 82.4–97.4%** and is above one-shot for every model,
  by 15.5–17.2 points (a net 36–40 more questions right). Opus 5.6 reaches
  97.4% and Sonnet 5.6 97.0%.
- **Multi-turn against the full history:** for five models multi-turn is
  0.4–5.2 points higher, which is not significant (p = 0.07–1) and not proof
  that the two are equal. For Haiku 5.5, multi-turn is clearly ahead (82.4% against 70.0%; 48 questions right only
  multi-turn, 19 only with the full history). Multi-turn sends 40–89% of the
  full history's tokens.
- **One-shot LORE scores 67.0–81.5%** with 1,311 o200k tokens per question,
  9% of the full history's 14,890. It stays below the full history for five
  models; for Haiku 5.5 the two do not differ (67.0% and 70.0%).
- **Mem0 at 30 memories per speaker**, the depth Mem0's own LoCoMo
  evaluation uses, scores 54.5–70.8%: 3.4–9.0 points better than at 10
  (49.4–62.2%), not significantly for Haiku 5.5 and GPT-6-Luna. **LORE
  one-shot is still 10.7–18.5 points ahead of it** for every model, with fewer
  tokens (1,311 against 1,880 per question).
- **LORE's review kept almost nothing from these conversations:** one belief
  for one conversation, none for the other. LORE's session-end review keeps
  what a coding assistant should remember; a chat between two friends gives it
  little. These results measure LORE's session search.

| Model | Mem0, 10 per speaker | Mem0, 30 per speaker | LORE one-shot | LORE multi-turn | Full history |
|---|---:|---:|---:|---:|---:|
| Opus 5.6 | 62.2% (145) | 69.5% (162) | 80.3% (187) | 97.4% (227) | 97.0% (226) |
| Sonnet 5.6 | 61.8% (144) | 70.8% (165) | 81.5% (190) | 97.0% (226) | 95.3% (222) |
| GPT-6.2-Sol | 53.6% (125) | 60.1% (140) | 73.0% (170) | 88.8% (207) | 87.6% (204) |
| DeepSeek V4.1 Flash 1214 | 49.4% (115) | 54.5% (127) | 73.0% (170) | 88.8% (207) | 84.5% (197) |
| GPT-6-Luna | 52.4% (122) | 56.2% (131) | 67.0% (156) | 83.3% (194) | 78.1% (182) |
| Haiku 5.5 | 51.5% (120) | 54.9% (128) | 67.0% (156) | 82.4% (192) | 70.0% (163) |

Percent of 233 questions, right answers in brackets; sorted by multi-turn.
Every question has an answer in every arm. The judge is gpt-4o-2024-08-06
with the LLM-judge prompt Mem0 published for LoCoMo (see [method](#method)).

### Paired comparisons

Questions only the first arm got right / only the second, and an exact
two-sided sign test on those pairs. **Read these as descriptive:** questions
from one conversation are not independent, and there are only two
conversations.

| Model | Multi-turn vs one-shot | Multi-turn vs full history | Full history vs one-shot | One-shot vs Mem0, 30 | Mem0, 30 vs Mem0, 10 |
|---|---|---|---|---|---|
| Opus 5.6 | 42 / 2, p < 0.0001 | 1 / 0, p = 1.00 | 41 / 2, p < 0.0001 | 49 / 24, p = 0.0046 | 23 / 6, p = 0.0023 |
| Sonnet 5.6 | 38 / 2, p < 0.0001 | 8 / 4, p = 0.39 | 36 / 4, p < 0.0001 | 49 / 24, p = 0.0046 | 26 / 5, p = 0.0002 |
| GPT-6.2-Sol | 41 / 4, p < 0.0001 | 12 / 9, p = 0.66 | 37 / 3, p < 0.0001 | 55 / 25, p = 0.0010 | 22 / 7, p = 0.0081 |
| DeepSeek V4.1 Flash 1214 | 44 / 7, p < 0.0001 | 18 / 8, p = 0.08 | 39 / 12, p = 0.0002 | 65 / 22, p < 0.0001 | 19 / 7, p = 0.03 |
| GPT-6-Luna | 43 / 5, p < 0.0001 | 24 / 12, p = 0.07 | 41 / 15, p = 0.0007 | 52 / 27, p = 0.0066 | 18 / 9, p = 0.12 |
| Haiku 5.5 | 49 / 13, p < 0.0001 | 48 / 19, p = 0.0005 | 34 / 27, p = 0.44 | 60 / 32, p = 0.0046 | 23 / 15, p = 0.26 |

### By category

Mean of the six models. Open-domain has 13 questions, all from one
conversation.

| Arm | Multi-hop (43) | Temporal (63) | Open-domain (13) | Single-hop (114) |
|---|---:|---:|---:|---:|
| Mem0, 10 per speaker | 42.6% | 53.7% | 59.0% | 60.2% |
| Mem0, 30 per speaker | 60.5% | 54.5% | 55.1% | 65.5% |
| LORE one-shot | 54.3% | 90.2% | 52.6% | 74.1% |
| LORE multi-turn | 76.4% | 96.6% | 84.6% | 91.4% |
| Full history | 79.8% | 89.9% | 62.8% | 87.6% |

Temporal questions separate Mem0 from LORE most. Going from 10 to 30
memories per speaker helps Mem0 on multi-hop questions, not on temporal ones.

### Token F1

LoCoMo's own token F1 against the gold answer, as a second number. It scores
a right answer in other words as wrong (a date in another format can score
0), and multi-turn answers are longer, which lowers their F1 more than their
accuracy.

| Model | Mem0, 10 | Mem0, 30 | One-shot | Multi-turn | Full history |
|---|---:|---:|---:|---:|---:|
| Opus 5.6 | 42.2 | 46.2 | 63.0 | 72.5 | 75.7 |
| Sonnet 5.6 | 40.4 | 45.6 | 62.0 | 62.6 | 69.2 |
| GPT-6.2-Sol | 36.9 | 40.8 | 53.3 | 58.4 | 61.6 |
| DeepSeek V4.1 Flash 1214 | 33.0 | 38.2 | 53.2 | 53.0 | 63.9 |
| GPT-6-Luna | 35.5 | 38.8 | 46.0 | 52.2 | 55.9 |
| Haiku 5.5 | 31.1 | 34.1 | 40.6 | 39.0 | 44.1 |

## Tokens per question

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../assets/benchmark/locomo-0.62.53-tokens-dark.svg">
  <img src="../assets/benchmark/locomo-0.62.53-tokens.svg" width="900" alt="Bar chart of o200k tokens sent per question on 2 of LoCoMo's 10 conversations: full history 14,890; Mem0 at 30 memories per speaker 1,880 and at 10 per speaker 812; LORE one-shot 1,311; LORE multi-turn 5,910 to 13,307 by model.">
</picture>

Every token number is o200k, one tokenizer for every model: the text sent to
the model, that is the instructions, the memory or history and the question.
Multi-turn adds up every model call of a question, each of which resends the
conversation with the model's commands and LORE's output. Left out: the CLIs'
own prompts, tool definitions and hidden reasoning. One-shot, full history
and both Mem0 arms send the same text to every model.

| Arm | o200k tokens per question | Against the full history |
|---|---:|---:|
| Full history | 14,890 | 100% |
| Mem0, 30 per speaker | 1,880 | 12.6% |
| Mem0, 10 per speaker | 812 | 5.5% |
| LORE one-shot | 1,311 | 8.8% |
| LORE multi-turn | 5,910 (Haiku 5.5) to 13,307 (DeepSeek V4.1 Flash 1214) | 39.7–89.4% |

| Model | lore commands per question | Opened a session | Opened a session with the evidence | o200k tokens per question |
|---|---:|---:|---:|---:|
| Opus 5.6 | 2.7 | 39.9% | 38.2% | 7,743 |
| Sonnet 5.6 | 2.3 | 74.2% | 69.1% | 6,590 |
| GPT-6.2-Sol | 2.5 | 100.0% | 89.3% | 9,279 |
| DeepSeek V4.1 Flash 1214 | 3.8 | 87.6% | 77.3% | 13,307 |
| GPT-6-Luna | 2.0 | 75.1% | 60.9% | 11,249 |
| Haiku 5.5 | 2.4 | 71.2% | 61.8% | 5,910 |

Multi-turn, per model: commands that ran (at most 10), the share of questions
where the model read a session (`lore session`), and the share where it read a
session holding the question's evidence. These conversations are short for a
memory benchmark (15,970 and 12,082 o200k tokens), so the full history fits
easily into every model's context, and the token savings are smaller than on
LongMemEval_S.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../assets/benchmark/locomo-0.62.53-tradeoff-dark.svg">
  <img src="../assets/benchmark/locomo-0.62.53-tradeoff.svg" width="900" alt="Bar chart of extra o200k tokens per additional right answer over LORE one-shot on 2 of LoCoMo's 10 conversations: multi-turn 29,800 to 75,500 per right answer by model; full history 81,100 to 121,700, and 452,000 for Haiku 5.5, whose gain over one-shot is not significant.">
</picture>

What one more right answer costs, starting from one-shot LORE, the cheapest
LORE arm, which beats Mem0 at either depth: extra o200k tokens on all 233 questions
divided by the right answers gained. Multi-turn buys a right answer for fewer
tokens than the full history for every model.

## Method

- **Data.** `data/locomo10.json` of
  [snap-research/locomo](https://github.com/snap-research/locomo) at commit
  cbfbc1d (sha256 79fa87e9…), CC BY-NC 4.0. The first two conversations by
  sample id; categories 1–4 read from the file's labels and the authors'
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
  review kept 1 belief for one conversation and none for the other. One-shot:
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
  judged once. 20 verdicts of the first four arms read by hand: 18 agree, 2
  are borderline; the judge is lenient on paraphrase and on relative dates,
  strict on partial lists.
- **F1.** LoCoMo's token F1 from the authors' evaluation code.

## Limits

- **Two conversations, 233 questions:** a pilot, not a LoCoMo score. A run on
  all 10 conversations is under way. Questions from one conversation are not
  independent, so the tests above are descriptive.
- **No adversarial questions** (category 5), as most evaluations do.
- **Short histories.** About 14,900 o200k tokens on average: the easy case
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
