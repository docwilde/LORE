import { expect, test } from 'claude-code/testing'
import type { On } from 'claude-code'

const PANE = {
  plugin: 'lore-panel',
  surface: 'terminal',
  component: 'Pane',
  requestId: 'lore-panel',
  props: {
    title: 'LORE',
    isFocused: true,
    bodyColumns: 60,
    placement: 'dock',
    scroll: { offset: 0, bodyRows: 40 },
    view: {},
  },
} as const

const CWD = "/work/it's here"

const RAW = {
  action: 'add',
  kind: 'memory',
  scope: 'user',
  text: 'Staged fact \u001b[31mwith an escape\u202e and an override',
  writer: 'model',
}

const REPLIES: Record<string, unknown> = {
  store_status_v1: { active_beliefs: 2, root: '/store' },
  transcript_identity: { slug: '-work-its-here' },
  beliefs: [
    {
      id: 7,
      subject: 'project:-work-its-here',
      claim: 'The panel reads through the native carrier.',
      claim_truncated: false,
      confidence: 0.9,
      evidence_count: 1,
      recency: '2026-12-21T10:00:00Z',
    },
  ],
  belief_display_v1: {
    claim: 'The panel reads through the native carrier.',
    complete: true,
    redacted: false,
  },
  evidence: [
    {
      created: '2026-12-20T09:00:00Z',
      project: '',
      source_engine: 'claude',
      note: 'Seen in the probe run.',
      note_truncated: false,
    },
  ],
  pending_page_v1: {
    has_more: false,
    next_cursor: null,
    unavailable_count: 0,
    items: [
      { pid: '20261221-00', kind: 'memory', action: 'add', scope: 'user', text: RAW.text },
      { pid: 'x; rm -rf ~', kind: 'memory', action: 'add', scope: 'user', text: 'bad id' },
    ],
  },
  pending_review_v1: {
    pid: '20261221-00',
    sha256: 'abcdef0123456789abcdef',
    complete: true,
    raw: JSON.stringify(RAW),
  },
  memory_entries_v1: [{ text: 'A curated fact.', source: 'claude', redacted: false }],
}

/** `/lore-panel <args>`, as the person types it. */
const typed = (args: string) =>
  ({
    command: 'lore-panel',
    args,
    origin: { kind: 'composer' },
    presentation: { isFullscreen: true, columns: 200 },
  }) as const

const ran = (stdout: string) => ({
  value: {
    exitCode: 0,
    stdout,
    stderr: '',
    isStdoutTruncated: false,
    isStderrTruncated: false,
  },
})

// A reply given as a function is asked anew on every call.
const answer = (reply: unknown) =>
  typeof reply === 'function' ? (reply as () => unknown)() : reply

/** Stands for the engine and for lore-rs, and records every command line. */
function engine(on: On, replies = REPLIES) {
  const calls: { argv: readonly string[]; op: string }[] = []
  const copied: string[] = []
  on('command.register', () => ({ value: { command: 'lore-panel' } }))
  on('ui.open', () => ({ value: { isPlaced: true } }))
  on('ui.scroll', () => ({}))
  on('ui.focus', () => ({}))
  on('ui.panes', () => ({ value: [] }))
  on('ui.copy', (_, e) => {
    copied.push(e.text)

    return { value: { isCopied: true } }
  })
  on('session.cwd', () => ({ value: CWD }))
  on('env.get', () => ({ value: undefined }))
  on('process.run', (_, e) => {
    if (e.argv[0] === 'sh') return ran('/opt/lore/bin/lore-rs\n')
    if (e.argv[1] === 'status') {
      calls.push({ argv: e.argv, op: 'status' })

      return ran(JSON.stringify({ pending: 3, memory: { user_chars: 90, user_cap_chars: 100 } }))
    }
    const { op } = JSON.parse(e.init?.stdin ?? '{}') as { op: string }
    calls.push({ argv: e.argv, op })

    return ran(
      `{"type":"hello","proto":1}\n${JSON.stringify({ type: 'reply', id: 1, ok: true, value: answer(replies[op]) })}\n`,
    )
  })

  return { calls, copied }
}

test('the command opens the pane on the belief list, and a row opens its evidence', async ($, on) => {
  engine(on)
  await $.command.run(typed(''))
  const ui = await $.ui.mount(PANE)

  expect((await ui.find({ type: 'Text', text: /this project/ }))?.text).toContain('#7')
  await ui.press({ key: 'belief:7' })
  expect(await ui.find({ type: 'Text', text: /Seen in the probe run/ })).toBeDefined()
  // The command is readable even where a clipboard does not reach.
  expect(await ui.find({ type: 'Text', text: /belief retract 7 --reason/ })).toBeDefined()
  await ui.press({ key: 'back' })
  expect(await ui.find({ key: 'belief:7' })).toBeDefined()
  await ui.unmount()
})

test('a review shows the whole proposal and hands the decision to a terminal', async ($, on) => {
  const { calls, copied } = engine(on)
  await $.command.run(typed('pending'))
  const ui = await $.ui.mount(PANE)
  await ui.press({ key: 'proposal:20261221-00' })

  const text = await ui.find({ type: 'Text', text: /Staged fact/ })
  // Nothing is dropped: the escape and the override are spelled out.
  expect(text?.text).toBe('Staged fact \\u{1b}[31mwith an escape\\u{202e} and an override')
  expect(await ui.find({ type: 'Text', text: /hidden characters/ })).toBeDefined()
  await ui.press({ key: 'copy' })
  expect(copied).toEqual([
    "cd '/work/it'\\''s here' && LORE_ROOT='/store' '/opt/lore/bin/lore-rs' approve 20261221-00",
  ])

  // The panel only ever reads: no command line it ran can decide anything.
  for (const { argv } of calls) expect(['bridge', 'status']).toContain(argv[1])
  await ui.unmount()
})

test('a proposal whose id is not a plain id is never put in a command', async ($, on) => {
  const { calls } = engine(on)
  await $.command.run(typed('pending'))
  const ui = await $.ui.mount(PANE)
  await ui.press({ key: 'proposal:x; rm -rf ~' })

  expect(await ui.find({ type: 'Text', text: /unusable id/ })).toBeDefined()
  expect(calls.map(call => call.op)).not.toContain('pending_review_v1')
  await ui.unmount()
})

test('the memory tab shows curated facts and their use of the cap', async ($, on) => {
  engine(on)
  await $.command.run(typed('memory'))
  const ui = await $.ui.mount(PANE)

  expect(await ui.find({ type: 'Text', text: /A curated fact/ })).toBeDefined()
  expect(await ui.find({ type: 'Text', text: /90 of 100 chars \(90%\)/ })).toBeDefined()
  await ui.unmount()
})

test('a carrier that refuses is reported in words', async ($, on) => {
  on('command.register', () => ({ value: { command: 'lore-panel' } }))
  on('ui.open', () => ({ value: { isPlaced: true } }))
  on('ui.scroll', () => ({}))
  on('session.cwd', () => ({ value: CWD }))
  on('env.get', () => ({ value: undefined }))
  on('process.run', () =>
    ran('{"type":"hello","proto":1}\n{"type":"reply","id":1,"ok":false,"error":"unavailable_operation"}\n'),
  )
  await $.command.run(typed(''))
  const ui = await $.ui.mount(PANE)

  expect(await ui.find({ type: 'Text', text: /too old/ })).toBeDefined()
  await ui.unmount()
})

test('a zero width space cannot make one action read as another', async ($, on) => {
  const raw = JSON.stringify({ ...RAW, action: 're\u200bmove', match: 'old fact' })
  engine(on, {
    ...REPLIES,
    pending_review_v1: { pid: '20261221-00', sha256: 'ab', complete: true, raw },
  })
  await $.command.run(typed('pending'))
  const ui = await $.ui.mount(PANE)
  await ui.press({ key: 'proposal:20261221-00' })

  expect(await ui.find({ type: 'Text', text: /"re\\u\{200b\}move"/ })).toBeDefined()
  expect(await ui.find({ type: 'Text', text: /"remove"/ })).toBeUndefined()
  await ui.unmount()
})

test('a belief that fails to reload leaves nothing to decide on', async ($, on) => {
  const replies = { ...REPLIES }
  engine(on, replies)
  await $.command.run(typed(''))
  const ui = await $.ui.mount(PANE)
  await ui.press({ key: 'belief:7' })
  expect(await ui.find({ key: 'copy-reject' })).toBeDefined()

  replies.belief_display_v1 = undefined
  replies.beliefs = 'not a list'
  await ui.press({ key: 'reload' })

  expect(await ui.find({ key: 'copy-reject' })).toBeUndefined()
  expect(await ui.find({ type: 'Text', text: /sent no list/ })).toBeDefined()
  await ui.unmount()
})

test('an id the CLI would read as an option is refused', async ($, on) => {
  const { calls } = engine(on, {
    ...REPLIES,
    pending_page_v1: {
      has_more: false,
      next_cursor: null,
      unavailable_count: 0,
      items: [{ pid: '--all', kind: 'memory', action: 'add', scope: 'user', text: 'x' }],
    },
  })
  await $.command.run(typed('pending'))
  const ui = await $.ui.mount(PANE)
  await ui.press({ key: 'proposal:--all' })

  expect(await ui.find({ type: 'Text', text: /unusable id/ })).toBeDefined()
  expect(calls.map(call => call.op)).not.toContain('pending_review_v1')
  await ui.unmount()
})

test('a trail longer than one page is read to its end, newest first', async ($, on) => {
  const note = (day: number, extra = {}) => ({
    created: `2026-01-${day}`,
    project: '',
    note: `note ${day}`,
    note_truncated: false,
    ...extra,
  })
  let page = 0
  engine(on, {
    ...REPLIES,
    evidence: () => (page++ === 0 ? [note(10, { trail_truncated: true })] : [note(11)]),
  })
  await $.command.run(typed(''))
  const ui = await $.ui.mount(PANE)
  await ui.press({ key: 'belief:7' })

  expect(page).toBe(2)
  expect(await ui.find({ type: 'Text', text: /Evidence \(2\), newest first/ })).toBeDefined()
  await ui.unmount()
})

test('a look-alike letter in the action is spelled out', async ($, on) => {
  const raw = JSON.stringify({ ...RAW, action: 'r\u0435move' })
  engine(on, {
    ...REPLIES,
    pending_review_v1: { pid: '20261221-00', sha256: 'ab', complete: true, raw },
  })
  await $.command.run(typed('pending'))
  const ui = await $.ui.mount(PANE)
  await ui.press({ key: 'proposal:20261221-00' })

  expect(await ui.find({ type: 'Text', text: /"r\\u\{435\}move"/ })).toBeDefined()
  await ui.unmount()
})

test('an invisible joiner is spelled out, an emoji is left alone', async ($, on) => {
  const raw = JSON.stringify({ ...RAW, text: 'go \u2714\ufe0f re\u034fmove' })
  engine(on, {
    ...REPLIES,
    pending_review_v1: { pid: '20261221-00', sha256: 'ab', complete: true, raw },
  })
  await $.command.run(typed('pending'))
  const ui = await $.ui.mount(PANE)
  await ui.press({ key: 'proposal:20261221-00' })

  const text = await ui.find({ type: 'Text', text: /^go / })
  expect(text?.text).toBe('go \u2714\ufe0f re\\u{34f}move')
  await ui.unmount()
})
