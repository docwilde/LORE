import { atom, read, update } from 'claude-code'
import type { EngineInterface, Register } from 'claude-code'

import type {
  Belief,
  MemoryScope,
  PanelState,
  Proposal,
  Tab,
  ToolRun,
} from '../types'
import {
  LoreError,
  PAGE,
  ask,
  isPid,
  promptArgs,
  readCarrier,
  readEvidence,
  readSlug,
  readStatus,
  readStore,
  readTools,
  reveal,
  toBeliefs,
  toFacts,
  toProposals,
  toReview,
  useCarrier,
} from './lore'
import { panel } from './views'
import type { Actions } from './views'

const PANE = 'lore-panel'

const NO_COUNTS: PanelState['counts'] = {
  beliefs: null,
  pending: null,
  userChars: null,
  userCap: null,
  projectChars: null,
  projectCap: null,
}

const START: PanelState = {
  tab: 'beliefs',
  cwd: '',
  slug: '',
  carrier: { bin: 'lore-rs', root: '', skills: '', canPrompt: false },
  isLoading: false,
  error: '',
  notice: '',
  warning: '',
  counts: NO_COUNTS,
  beliefs: { query: '', offset: 0, hasMore: false, rows: [] },
  belief: null,
  pending: { cursor: '', back: [], next: '', unavailable: 0, items: [] },
  review: null,
  memory: { scope: 'user', facts: [] },
  tools: { before: 0, back: [], next: 0, rows: [] },
  tool: null,
}

// Change the tag when PanelState changes: it declines what an earlier version
// stored, which outlives a reload.
const view = atom({ plugin: 'lore-panel', key: 'panel' } as const, START, {
  shape: 'panel-5',
})

// Only the newest load may write: a slow reply must not replace a later view.
let latest = 0
let counting = 0
// The terminal is the child's while a decision is open: one at a time.
let deciding = false

type Patch = (state: PanelState) => Partial<PanelState>

async function patch($: EngineInterface, change: Patch) {
  await update($, view, state => ({ ...state, ...change(state) }))
}

/** Answers this load's number if it is still the newest once written, else 0. */
async function load(
  $: EngineInterface,
  work: (cwd: string) => Promise<Patch>,
) {
  const mine = ++latest
  await patch($, () => ({ isLoading: true, error: '', notice: '' }))
  let change: Patch
  try {
    const cwd = await $.session.cwd()
    const made = await work(cwd)
    change = state => ({ ...made(state), cwd, isLoading: false })
  } catch (error) {
    const text = error instanceof LoreError ? error.message : 'The panel failed to load that.'
    // Nothing read before the failure may stay up to be decided on.
    change = () => ({ isLoading: false, error: text, belief: null, review: null })
  }
  // Checked inside the write, which the store may run again after another one.
  await patch($, state => (mine === latest ? change(state) : {}))

  return mine === latest ? mine : 0
}

async function toTop($: EngineInterface) {
  // Refused where the pane is not up; the drawing is right either way.
  await $.ui.scroll({ in: PANE, to: 'start' }).catch(() => {})
}

// The keyboard lands on the first thing worth pressing, so Enter never falls on
// the pane's close mark. Refused while the pane does not hold the keys.
async function aim($: EngineInterface, key: string) {
  await $.ui.focus({ requestId: PANE, key }).catch(() => {})
}

async function loadCounts($: EngineInterface) {
  const mine = ++counting
  const cwd = await $.session.cwd()
  const [store, status, slug] = await Promise.all([
    readStore($, cwd).catch(() => null),
    readStatus($, cwd).catch(() => null),
    readSlug($, cwd).catch(() => null),
  ])
  // A read that failed leaves no number standing from before, and says so.
  const counts = { ...NO_COUNTS, ...status, beliefs: store?.beliefs ?? null }
  const isWhole = store !== null && status !== null && slug !== null
  const warning = isWhole ? '' : 'Some counts could not be read. Press r.'
  await patch($, () =>
    mine === counting ? { counts, slug: slug ?? '', warning } : {},
  )
}

async function loadBeliefs($: EngineInterface, query: string, offset: number) {
  const mine = await load($, async cwd => {
    const fields = { offset, limit: PAGE + 1 }
    const value =
      query === ''
        ? await ask($, cwd, 'beliefs', fields)
        : await ask($, cwd, 'beliefs_filtered_v1', { ...fields, query })
    const rows = toBeliefs(value)

    return () => ({
      tab: 'beliefs',
      belief: null,
      beliefs: {
        query,
        offset,
        hasMore: rows.length > PAGE,
        rows: rows.slice(0, PAGE),
      },
    })
  })
  if (mine === 0) return 0
  await toTop($)
  const first = (await read($, view)).beliefs.rows[0]
  if (first !== undefined) await aim($, `belief:${first.id}`)

  return mine
}

async function openBelief($: EngineInterface, row: Belief) {
  const isNewest = await load($, async cwd => {
    const shown = await ask($, cwd, 'belief_display_v1', { belief_id: row.id })
    const trail = await readEvidence($, cwd, row.id)
    const linked = await readTools($, cwd, { limit: PAGE, belief: row.id }).catch(
      () => null,
    )
    const carrier = await readCarrier($, cwd)
    const display = (typeof shown === 'object' && shown !== null ? shown : {}) as {
      claim?: unknown
      complete?: unknown
      redacted?: unknown
    }
    const { claim } = display
    if (typeof claim !== 'string') throw new LoreError('lore-rs sent no claim.')

    return () => ({
      carrier,
      belief: {
        row,
        claim: reveal(claim),
        complete: display.complete === true,
        redacted: display.redacted === true,
        ...trail,
        linked,
      },
    })
  })
  if (!isNewest) return
  await toTop($)
  await aim($, 'back')
}

async function loadPending($: EngineInterface, cursor: string, back: string[]) {
  const mine = await load($, async cwd => {
    const value = await ask($, cwd, 'pending_page_v1', {
      limit: PAGE,
      ...(cursor === '' ? {} : { cursor }),
    })
    const page = toProposals(value)

    return () => ({
      tab: 'pending',
      review: null,
      pending: { cursor, back, ...page },
    })
  })
  if (mine === 0) return 0
  await toTop($)
  const first = (await read($, view)).pending.items[0]
  if (first !== undefined) await aim($, `proposal:${first.pid}`)

  return mine
}

async function loadTools($: EngineInterface, before: number, back: number[]) {
  const mine = await load($, async cwd => {
    const rows = await readTools($, cwd, { limit: PAGE + 1, before })
    const shown = rows.slice(0, PAGE)
    const next = rows.length > PAGE ? shown[shown.length - 1]!.id : 0

    return () => ({
      tab: 'tools',
      tool: null,
      tools: { before, back, next, rows: shown },
    })
  })
  if (mine === 0) return
  await toTop($)
  const first = (await read($, view)).tools.rows[0]
  if (first !== undefined) await aim($, `tool:${first.id}`)
}

async function openTool($: EngineInterface, row: ToolRun) {
  latest++
  await patch($, () => ({ tool: row, isLoading: false, error: '', notice: '' }))
  await toTop($)
  await aim($, 'back')
}

async function turnTools($: EngineInterface, way: 'next' | 'previous') {
  const { before, back, next } = (await read($, view)).tools
  if (way === 'next') await loadTools($, next, [...back, before])
  else await loadTools($, back[back.length - 1] ?? 0, back.slice(0, -1))
}

async function openProposal($: EngineInterface, row: Proposal) {
  if (!isPid(row.pid)) {
    await patch($, () => ({ error: 'That proposal has an unusable id.' }))

    return
  }
  const isNewest = await load($, async cwd => {
    const value = await ask($, cwd, 'pending_review_v1', { pid: row.pid })
    const review = toReview(value, row.pid)
    const carrier = await readCarrier($, cwd)

    return () => ({ review, carrier })
  })
  if (!isNewest) return
  await toTop($)
  await aim($, 'back')
}

async function loadMemory($: EngineInterface, scope: MemoryScope) {
  const isNewest = await load($, async cwd => {
    const facts = toFacts(await ask($, cwd, 'memory_entries_v1', { scope }))

    return () => ({ tab: 'memory', memory: { scope, facts } })
  })
  if (isNewest) await toTop($)
}

// A tab opens on its list, read again with the counts: what is stored may have
// moved. Together, so the first list already knows which project is this one.
async function showTab($: EngineInterface, tab: Tab) {
  const state = await read($, view)
  const list =
    tab === 'beliefs'
      ? loadBeliefs($, state.beliefs.query, state.beliefs.offset)
      : tab === 'pending'
        ? loadPending($, '', [])
        : tab === 'tools'
          ? loadTools($, 0, [])
          : loadMemory($, state.memory.scope)
  await Promise.all([loadCounts($), list])
}

async function reload($: EngineInterface) {
  const state = await read($, view)
  if (state.tab === 'beliefs' && state.belief !== null) {
    // Confidence and date come with the list, so read the list first.
    const { id } = state.belief.row
    const mine = await loadBeliefs($, state.beliefs.query, state.beliefs.offset)
    const after = await read($, view)
    // Back or another press since means the belief stays closed. A list that
    // failed to load still holds the old rows: open none of them.
    if (mine === 0 || mine !== latest || after.error !== '') return
    const row = after.beliefs.rows.find(one => one.id === id)
    if (row !== undefined) await openBelief($, row)
    else {
      await patch($, () => ({
        notice: `Belief #${id} left this page: retracted, or moved by newer evidence.`,
      }))
    }
    await loadCounts($)
  } else {
    // From a review this goes back to the queue: it may be decided by now.
    await showTab($, state.tab)
  }
}

// Back to the list as it was, with the keyboard on the row just read.
async function goBack($: EngineInterface) {
  latest++ // A reply still under way must not reopen what was just closed.
  const { belief, review, tool } = await read($, view)
  await patch($, () => ({
    belief: null,
    review: null,
    tool: null,
    isLoading: false,
    error: '',
    notice: '',
  }))
  if (review !== null) await aim($, `proposal:${review.pid}`)
  else if (belief !== null) await aim($, `belief:${belief.row.id}`)
  else if (tool !== null) await aim($, `tool:${tool.id}`)
}

// Hands `lore-rs` the terminal, then reads what became of it.
async function decide($: EngineInterface, kind: 'pending' | 'belief', id: string) {
  if (deciding) return
  deciding = true
  try {
    const { carrier, cwd } = await read($, view)
    let failed: boolean
    try {
      const argv = promptArgs(carrier.bin, kind, id)
      failed = (await $.process.run(argv, { cwd, terminal: true })).exitCode !== 0
    } catch {
      // No terminal to hand over here (a remote client, a headless run).
      await patch($, state => ({
        carrier: { ...state.carrier, canPrompt: false },
        notice: 'The terminal cannot be handed over here. Run the command instead.',
      }))

      return
    }
    await showOutcome($, kind, id, failed)
  } finally {
    deciding = false
  }
}

// An exit code does not say whether anything was decided, so LORE is asked.
async function showOutcome(
  $: EngineInterface,
  kind: 'pending' | 'belief',
  id: string,
  failed: boolean,
) {
  const trouble = 'lore-rs reported a failure. Check before retrying.'
  if (kind === 'belief') {
    await reload($)
    if (failed) await patch($, state => ({ carrier: { ...state.carrier, canPrompt: false } }))
    // A reload that found the belief gone has already said so.
    const notice = failed ? trouble : `Back from the review of belief #${id}.`
    await patch($, state => (failed || state.notice === '' ? { notice } : {}))

    return
  }
  const cwd = await $.session.cwd()
  // LORE answers `review_changed` for a proposal that has left the queue.
  const after = await ask($, cwd, 'pending_review_v1', { pid: id }).then(
    () => 'pending',
    error => (error instanceof LoreError && error.code === 'review_changed' ? 'gone' : 'unknown'),
  )
  if (failed && after === 'pending') {
    // It could not ask here, or could not apply: keep the review, with the command.
    await patch($, state => ({
      carrier: { ...state.carrier, canPrompt: false },
      notice: `${trouble} Press b and reopen to try here again.`,
    }))

    return
  }
  const [mine] = await Promise.all([loadPending($, '', []), loadCounts($)])
  if (mine === 0) return
  const notice = failed
    ? trouble
    : after === 'gone'
      ? `${id} is no longer pending.`
      : after === 'pending'
        ? `Nothing decided: ${id} is still pending.`
        : `Could not check ${id}. Press r.`
  await patch($, () => ({ notice }))
}

async function turnPending($: EngineInterface, way: 'next' | 'previous') {
  const { cursor, back, next } = (await read($, view)).pending
  if (way === 'next') await loadPending($, next, [...back, cursor])
  else await loadPending($, back[back.length - 1] ?? '', back.slice(0, -1))
}

async function copy(
  $: EngineInterface,
  what: string,
  text: string,
  surface: Parameters<Actions['copy']>[2],
) {
  const seen = latest
  const done = await $.ui.copy({ text, surface })
  const notice = done.isCopied
    ? `Copied the ${what}. Paste it in a terminal.`
    : `Not copied (${done.reason}). Select the command text instead.`
  // Only the notice: a failed read stays on screen. A view opened meanwhile is
  // not told it was the one copied.
  await patch($, () => (seen === latest ? { notice } : {}))
}

async function open($: EngineInterface, tab: Tab | null) {
  const opened = await $.ui.open({ id: PANE, title: 'LORE', focus: true, columns: 64 })
  await showTab($, tab ?? (await read($, view)).tab)

  return opened
}

const TABS: readonly string[] = ['beliefs', 'pending', 'memory', 'tools']

export const register: Register = (on, options) => {
  useCarrier(options.carrier)

  on('session.start', async ($, e, next) => {
    await $.command.register({
      name: 'lore-panel',
      description: 'Open the LORE side panel [beliefs|pending|memory|tools]',
    })

    return next(e)
  })

  on('command.run', { command: 'lore-panel' }, async ($, e) => {
    const asked = e.args.trim()
    const opened = await open($, TABS.includes(asked) ? (asked as Tab) : null)

    return {
      text: opened.isPlaced ? 'LORE panel opened.' : `LORE panel not shown: ${opened.reason}`,
    }
  })

  // Background review stages proposals after a turn: keep the counts current.
  on('turn.complete', async ($, e, next) => {
    const done = await next(e)
    if ((await $.ui.panes()).some(pane => pane.id === PANE)) void loadCounts($)

    return done
  })

  on('ui.render', { component: 'Pane', requestId: PANE }, async ($, e) => {
    const state = await read($, view)
    const act: Actions = {
      showTab: tab => void showTab($, tab),
      reload: () => void reload($),
      focusFilter: () => void $.ui.focus({ requestId: PANE, key: 'filter' }),
      filter: query => void loadBeliefs($, query.trim().slice(0, 200), 0),
      turnBeliefs: offset => void loadBeliefs($, state.beliefs.query, offset),
      openBelief: row => void openBelief($, row),
      turnPending: way => void turnPending($, way),
      openProposal: row => void openProposal($, row),
      back: () => void goBack($),
      showScope: scope => void loadMemory($, scope),
      decide: (kind, id) => void decide($, kind, id),
      openTool: row => void openTool($, row),
      turnTools: way => void turnTools($, way),
      copy: (what, text, surface) => void copy($, what, text, surface),
    }

    return panel($.ui.resolve(e), state, e.props.isFocused, e.props.bodyColumns, act)
  })
}
