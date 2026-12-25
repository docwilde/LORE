import { expect, test } from 'claude-code/testing'
import type { TestBody } from 'claude-code/testing'
import type { On } from 'claude-code'

const PANE = {
  plugin: 'lore',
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

type Run = { argv: readonly string[]; init?: { stdin?: string; terminal?: true; env?: unknown } }

/**
 * Stands for the engine and for lore-rs, and records every command line. The
 * kit takes one hook per call, so `first` answers a run before it falls here.
 */
function engine(on: On, replies = REPLIES, first?: (e: Run) => unknown) {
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
    const special = first?.(e)
    if (special !== undefined) return special as ReturnType<typeof ran>
    if (e.argv[1] === 'carrier-path') return ran('/opt/lore/bin/lore-rs\n')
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

test('the counts are those of the project the session works in', async ($, on) => {
  const { calls } = engine(on)
  await $.command.run(typed(''))
  const ui = await $.ui.mount(PANE)

  const status = calls.filter(({ op }) => op === 'status')
  expect(status.length).toBeGreaterThan(0)
  for (const { argv } of status) expect(argv.slice(1)).toEqual(['status', '--cwd', CWD])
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
  on('process.run', (_, e) =>
    e.argv[1] === 'carrier-path'
      ? ran('/opt/lore/bin/lore-rs\n')
      : ran('{"type":"hello","proto":1}\n{"type":"reply","id":1,"ok":false,"error":"unavailable_operation"}\n'),
  )
  await $.command.run(typed(''))
  const ui = await $.ui.mount(PANE)

  expect(await ui.find({ type: 'Text', text: /too old/ })).toBeDefined()
  await ui.unmount()
})

test('the panel runs the binary the plugin launcher names, and asks for it once it is there', async ($, on) => {
  let isInstalled = false
  const launchers: string[] = []
  const { calls } = engine(on, REPLIES, e => {
    if (e.argv[1] !== 'carrier-path') return undefined
    launchers.push(e.argv[0]!)

    return isInstalled ? undefined : { value: { ...ran('').value, exitCode: 1 } }
  })
  await $.command.run(typed(''))
  const ui = await $.ui.mount(PANE)
  expect(await ui.find({ type: 'Text', text: /Run \/lore:setup once/ })).toBeDefined()
  expect(calls).toEqual([])

  isInstalled = true
  await $.command.run(typed(''))
  expect(await ui.find({ key: 'belief:7' })).toBeDefined()
  for (const one of launchers) expect(one).toMatch(/^\/.*\/bin\/lore$/)
  expect(new Set(calls.map(({ argv }) => argv[0]))).toEqual(new Set(['/opt/lore/bin/lore-rs']))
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

const RUNS = Array.from({ length: 21 }, (_, at) => ({
  id: 100 - at,
  tool: at === 0 ? 'Bash' : 'Read',
  outcome: at === 0 ? 'failure' : 'success',
  recorded_at: '2026-12-21 10:00:00',
  engine: 'claude',
  source: 'hook',
  session_id: 's',
  call_id: `c${at}`,
  action: at === 0 ? 'cargo test --locked' : null,
  excerpt: null,
}))

type Handoff = { argv: readonly string[]; env: unknown }

/**
 * `engine`, with a lore-rs that can ask at a handed terminal. `after` says what
 * the person did there: the exit code, and whether the proposal stayed.
 */
function asking(
  on: On,
  after: { code?: number; stays?: boolean; refused?: boolean } = {},
) {
  const handoffs: Handoff[] = []
  const listed: string[] = []
  const seen = engine(on, REPLIES, e => {
    if (e.init?.terminal) {
      if (after.refused) return { deny: 'no terminal here' }
      handoffs.push({ argv: e.argv, env: e.init.env })

      return {
        value: {
          exitCode: after.code ?? 0,
          stdout: '',
          stderr: '',
          isStdoutTruncated: false,
          isStderrTruncated: false,
        },
      }
    }
    if (e.argv[1] === 'tool-evidence') {
      listed.push(e.argv.slice(3).join(' '))

      return ran(JSON.stringify(RUNS))
    }
    const stdin = String(e.init?.stdin ?? '')
    if (stdin.includes('"op":"pending_review_v1"') && handoffs.length > 0 && !after.stays) {
      return ran('{"type":"reply","id":1,"ok":false,"error":"review_changed"}\n')
    }
    if (stdin.includes('"op":"store_status_v1"')) {
      return ran(
        '{"type":"hello","proto":1,"capabilities":["review_prompt_v1"]}\n' +
          '{"type":"reply","id":1,"ok":true,"value":{"active_beliefs":2,"root":"/store"}}\n',
      )
    }

    return undefined
  })

  return { ...seen, handoffs, listed }
}

async function reviewing($: Parameters<TestBody>[0]) {
  await $.command.run(typed('pending'))
  const ui = await $.ui.mount(PANE)
  await ui.press({ key: 'proposal:20261221-00' })

  return ui
}

test('d hands lore-rs the terminal, with nothing to copy', async ($, on) => {
  const { handoffs } = asking(on)
  const ui = await reviewing($)
  expect(await ui.find({ key: 'copy' })).toBeUndefined()
  await ui.press({ key: 'decide' })

  // The prompt, not a decision: no --expected, no environment of the panel's.
  expect(handoffs).toEqual([
    { argv: ['/opt/lore/bin/lore-rs', 'approve', '20261221-00'], env: undefined },
  ])
  expect(await ui.find({ type: 'Text', text: /20261221-00 is no longer pending/ })).toBeDefined()
  await ui.unmount()
})

test('a proposal left undecided is reported as still pending', async ($, on) => {
  asking(on, { stays: true })
  const ui = await reviewing($)
  await ui.press({ key: 'decide' })

  expect(await ui.find({ type: 'Text', text: /still pending/ })).toBeDefined()
  await ui.unmount()
})

test('a failure in lore-rs is never reported as a decision', async ($, on) => {
  asking(on, { code: 1, stays: true })
  const ui = await reviewing($)
  await ui.press({ key: 'decide' })

  expect(await ui.find({ type: 'Text', text: /reported a failure/ })).toBeDefined()
  expect(await ui.find({ type: 'Text', text: /no longer pending/ })).toBeUndefined()
  // The review stays, with the command as the way out.
  expect(await ui.find({ key: 'copy' })).toBeDefined()
  await ui.unmount()
})

test('where no terminal can be handed over, the command is offered', async ($, on) => {
  asking(on, { refused: true })
  const ui = await reviewing($)
  await ui.press({ key: 'decide' })

  expect(await ui.find({ key: 'copy' })).toBeDefined()
  expect(await ui.find({ type: 'Text', text: /cannot be handed over/ })).toBeDefined()
  await ui.unmount()
})

test('a belief of this project is decided at the lore-rs prompt', async ($, on) => {
  const { handoffs } = asking(on)
  await $.command.run(typed(''))
  const ui = await $.ui.mount(PANE)
  await ui.press({ key: 'belief:7' })
  expect(await ui.find({ key: 'copy-reject' })).toBeUndefined()
  await ui.press({ key: 'decide' })

  expect(handoffs.map(one => one.argv.slice(1))).toEqual([['belief', 'decide', '7']])
  expect(await ui.find({ type: 'Text', text: /Back from the review of belief #7/ })).toBeDefined()
  await ui.unmount()
})

test("another project's belief offers no decision", async ($, on) => {
  const elsewhere = [{ ...(REPLIES.beliefs as object[])[0], subject: 'project:-work-elsewhere' }]
  engine(on, { ...REPLIES, beliefs: elsewhere })
  await $.command.run(typed(''))
  const ui = await $.ui.mount(PANE)
  await ui.press({ key: 'belief:7' })

  expect(await ui.find({ key: 'decide' })).toBeUndefined()
  expect(await ui.find({ key: 'copy-accept' })).toBeUndefined()
  expect(await ui.find({ type: 'Text', text: /Another project/ })).toBeDefined()
  await ui.unmount()
})

test('the tool evidence tab pages by id and opens a call', async ($, on) => {
  const { listed } = asking(on)
  await $.command.run(typed('tools'))
  const ui = await $.ui.mount(PANE)

  expect(await ui.find({ type: 'Text', text: /cargo test --locked/ })).toBeDefined()
  await ui.press({ key: 'next' })
  // Twenty shown of twenty-one read: the next page starts below the twentieth.
  expect(listed.at(-1)).toContain('--before 81')
  await ui.press({ key: 'previous' })
  await ui.press({ key: 'tool:100' })
  expect(await ui.find({ type: 'Text', text: /none pinned/ })).toBeDefined()
  await ui.press({ key: 'back' })
  expect(await ui.find({ key: 'tool:100' })).toBeDefined()
  await ui.unmount()
})
