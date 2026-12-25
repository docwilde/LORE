// Reads LORE through its native carrier. The panel never sends a write: approve,
// reject, accept and retract are asked by `lore-rs` itself, on the terminal the
// panel hands it, where the person types the answer.
import type { EngineInterface } from 'claude-code'

import type {
  Belief,
  Carrier,
  Counts,
  Evidence,
  Fact,
  Field,
  MemoryScope,
  Proposal,
  Review,
  ToolRun,
} from '../../types'

export const PAGE = 20

const REVIEW_CHARS = 20000
const EVIDENCE_PAGE = 50
const EVIDENCE_MOST = 200

export type ReadOp =
  | 'beliefs'
  | 'beliefs_filtered_v1'
  | 'belief_display_v1'
  | 'evidence'
  | 'pending_page_v1'
  | 'pending_review_v1'
  | 'memory_entries_v1'
  | 'store_status_v1'
  | 'transcript_identity'

export class LoreError extends Error {
  constructor(
    message: string,
    /** lore-rs's own error code, where it gave one. */
    readonly code = '',
  ) {
    super(message)
  }
}

const MESSAGES: Record<string, string> = {
  output_too_large: 'Too large to show here. Read it with lore-rs in a terminal.',
  unavailable_operation: 'This lore-rs is too old for that view.',
  untrusted_write: 'LORE refused: not visible from this project.',
  timeout: 'LORE is busy. Reload.',
}

// `review_changed` means something different to each read.
const CHANGED: Partial<Record<ReadOp, string>> = {
  belief_display_v1: 'That belief changed or is gone. Reload the list.',
  evidence: 'That belief changed or is gone. Reload the list.',
  pending_page_v1: 'The queue changed while paging. Reload.',
  pending_review_v1: 'That proposal changed or is gone. Reload the queue.',
}

type Json = Record<string, unknown>

const isObject = (value: unknown): value is Json =>
  typeof value === 'object' && value !== null && !Array.isArray(value)

const str = (value: unknown): string => (typeof value === 'string' ? value : '')

const num = (value: unknown): number =>
  typeof value === 'number' && Number.isFinite(value) ? value : 0

const count = (value: unknown): number | null =>
  typeof value === 'number' ? value : null

const rowsOf = (value: unknown): Json[] => {
  if (!Array.isArray(value)) throw new LoreError('lore-rs sent no list.')

  return value.filter(isObject)
}

/**
 * Drops nothing: a character a terminal would act on, or that draws as nothing,
 * is spelled out, so stored text cannot look like something it is not.
 */
export function reveal(text: string): string {
  return text.replace(/\t/g, '  ').replace(HIDDEN, escape)
}

const escape = (one: string) => `\\u{${one.codePointAt(0)!.toString(16)}}`

// Controls, format characters, line separators, lone surrogates and all that
// draws as nothing. The one exception is the selector that colours an emoji.
const HIDDEN =
  /(?!\n)(?!(?<=\p{Extended_Pictographic})\u{fe0f})[\p{Cc}\p{Cf}\p{Zl}\p{Zp}\p{Cs}\p{Default_Ignorable_Code_Point}]/gu

// For what picks the operation: a look-alike letter must not pass either.
const spell = (text: string) => text.replace(/[^\x20-\x7e]/gu, escape)

const EXACT = ['action', 'kind', 'scope']

/** `reveal`, on one line, cut by code points so no surrogate is halved. */
export function line(text: string, max: number): string {
  const points = Array.from(reveal(text).replace(/\s+/g, ' ').trim())

  return points.length > max
    ? `${points.slice(0, Math.max(0, max - 1)).join('')}…`
    : points.join('')
}

export function scopeLabel(subject: string, slug: string): string {
  if (subject === 'user') return 'you'
  if (subject === 'user-model') return 'user model'
  if (slug !== '' && subject === `project:${slug}`) return 'this project'
  if (!subject.startsWith('project:')) return line(subject, 32)
  const name = subject.slice('project:'.length).replace(/^-home-[^-]+-?/, '')

  return line(name === '' ? '~' : name.slice(-32), 32)
}

export function parseReply(stdout: string, op: ReadOp): unknown {
  for (const text of stdout.split('\n')) {
    if (text === '') continue
    let frame: unknown
    try {
      frame = JSON.parse(text)
    } catch {
      continue
    }
    if (!isObject(frame) || frame.type !== 'reply' || frame.id !== 1) continue
    if (frame.ok === true) return frame.value
    const code = str(frame.error)
    const said = code === 'review_changed' ? CHANGED[op] : MESSAGES[code]
    throw new LoreError(said ?? `lore-rs: ${line(code, 80)}`, code)
  }
  throw new LoreError('lore-rs gave no reply.')
}

// The path the plugin's launcher gave. A miss is not kept: it may be installed.
let carrierPath = ''

/**
 * The binary LORE's own hooks run, asked of the plugin's launcher: LORE_RS, then
 * PATH, then the one the setup built. It builds nothing here.
 */
async function carrierBin($: EngineInterface): Promise<string> {
  if (carrierPath !== '') return carrierPath
  const launcher = `${$.plugin.root}/bin/lore`
  const found = await $.process
    .run([launcher, 'carrier-path'], { timeoutMs: 10000 })
    .catch(() => null)
  const path = found?.exitCode === 0 ? found.stdout.replace(/\n$/, '') : ''
  if (!path.startsWith('/')) {
    throw new LoreError('LORE has no matching lore-rs yet. Run /lore:setup once.')
  }
  carrierPath = path

  return path
}

// What a pasted command needs to reach the same binary, store and skills.
export async function readCarrier(
  $: EngineInterface,
  cwd: string,
): Promise<Carrier> {
  const bin = await carrierBin($)
  const stdout = await bridge($, cwd, 'store_status_v1')
  const store = parseReply(stdout, 'store_status_v1')

  return {
    bin,
    root: isObject(store) ? str(store.root) : '',
    skills: (await $.env.get('LORE_SKILLS_DIR')) ?? '',
    canPrompt: offers(stdout, 'review_prompt_v1'),
  }
}

async function run($: EngineInterface, args: string[], stdin?: string) {
  const bin = await carrierBin($)
  try {
    return await $.process.run([bin, ...args], {
      timeoutMs: 10000,
      ...(stdin === undefined ? {} : { stdin }),
    })
  } catch {
    carrierPath = '' // Moved or replaced since: look again next time.
    throw new LoreError('Cannot run lore-rs. Press r to look for it again.')
  }
}

async function bridge(
  $: EngineInterface,
  cwd: string,
  op: ReadOp,
  fields: Json = {},
) {
  const request = JSON.stringify({ ...fields, id: 1, op, cwd })

  return (await run($, ['bridge'], `${request}\n`)).stdout
}

export async function ask(
  $: EngineInterface,
  cwd: string,
  op: ReadOp,
  fields: Json = {},
): Promise<unknown> {
  return parseReply(await bridge($, cwd, op, fields), op)
}

/** Whether the carrier's greeting names this ability. */
function offers(stdout: string, ability: string) {
  try {
    const hello: unknown = JSON.parse(stdout.split('\n')[0] ?? '')

    return (
      isObject(hello) &&
      Array.isArray(hello.capabilities) &&
      hello.capabilities.includes(ability)
    )
  } catch {
    return false
  }
}

export async function readStore($: EngineInterface, cwd: string) {
  const value = await ask($, cwd, 'store_status_v1')
  const store = isObject(value) ? value : {}

  return { beliefs: count(store.active_beliefs), root: str(store.root) }
}

export async function readSlug($: EngineInterface, cwd: string) {
  const value = await ask($, cwd, 'transcript_identity')

  return isObject(value) ? str(value.slug) : ''
}

export async function readStatus(
  $: EngineInterface,
  cwd: string,
): Promise<Omit<Counts, 'beliefs'>> {
  const done = await run($, ['status', '--cwd', cwd])
  if (done.exitCode !== 0) throw new LoreError('lore-rs status failed.')
  const status: unknown = JSON.parse(done.stdout)
  const all = isObject(status) ? status : {}
  const memory = isObject(all.memory) ? all.memory : {}

  return {
    pending: count(all.pending),
    userChars: count(memory.user_chars),
    userCap: count(memory.user_cap_chars),
    projectChars: count(memory.project_chars),
    projectCap: count(memory.project_cap_chars),
  }
}

// Tool evidence has no bridge op; this is the CLI's own read.
export async function readTools(
  $: EngineInterface,
  cwd: string,
  query: { limit: number; before?: number; belief?: number },
): Promise<ToolRun[]> {
  const args = ['tool-evidence', 'list', '--cwd', cwd, '--limit', `${query.limit}`]
  if (query.before) args.push('--before', `${query.before}`)
  if (query.belief) args.push('--belief', `${query.belief}`)
  const done = await run($, args)
  if (done.exitCode !== 0) {
    throw new LoreError(`Tool evidence: ${line(done.stderr, 80)}`)
  }
  let value: unknown
  try {
    value = JSON.parse(done.stdout)
  } catch {
    value = null
  }

  return rowsOf(value).map(row => ({
    id: num(row.id),
    tool: line(str(row.tool), 80),
    outcome: line(str(row.outcome), 16),
    at: line(str(row.recorded_at).slice(0, 16), 16),
    engine: line(str(row.engine), 24),
    source: line(str(row.source), 24),
    session: line(str(row.session_id), 80),
    call: line(str(row.call_id), 80),
    action: reveal(str(row.action)),
    excerpt: line(str(row.excerpt), 40),
  }))
}

/** `lore-rs` asks and applies; the panel only names what to ask about. */
export function promptArgs(bin: string, kind: 'pending' | 'belief', id: string) {
  return kind === 'pending'
    ? [bin, 'approve', id]
    : [bin, 'belief', 'decide', id]
}

export function toBeliefs(value: unknown): Belief[] {
  return rowsOf(value).map(row => ({
    id: num(row.id),
    subject: str(row.subject),
    claim: reveal(str(row.claim)),
    truncated: row.claim_truncated === true,
    confidence: num(row.confidence),
    evidenceCount: num(row.evidence_count),
    recency: str(row.recency).slice(0, 10),
  }))
}

// The carrier pages the trail oldest first: read to its end, then turn it round.
export async function readEvidence(
  $: EngineInterface,
  cwd: string,
  id: number,
): Promise<{ evidence: Evidence[]; hasMoreEvidence: boolean }> {
  const all: Evidence[] = []
  let more = true
  for (let offset = 0; more && offset < EVIDENCE_MOST; offset += EVIDENCE_PAGE) {
    const rows = rowsOf(
      await ask($, cwd, 'evidence', {
        belief_id: id,
        offset,
        limit: EVIDENCE_PAGE,
      }),
    )
    more = rows.some(row => row.trail_truncated === true)
    for (const row of rows) {
      all.push({
        created: str(row.created).slice(0, 10),
        project: str(row.project),
        engine: line(str(row.source_engine), 24),
        note: reveal(str(row.note)),
        truncated: row.note_truncated === true,
      })
    }
  }

  return { evidence: all.reverse(), hasMoreEvidence: more }
}

export function toProposals(value: unknown): {
  items: Proposal[]
  next: string
  unavailable: number
} {
  if (!isObject(value)) throw new LoreError('lore-rs sent no pending page.')
  const items = rowsOf(value.items).map(row => ({
    pid: str(row.pid),
    kind: line(str(row.kind), 16),
    action: line(str(row.action), 16),
    scope: line(str(row.scope), 16),
    created: str(row.created).slice(0, 10),
    writer: line(str(row.writer), 16),
    summary: line(
      str(row.text) ||
        str(row.claim) ||
        str(row.path) ||
        str(row.name) ||
        str(row.description) ||
        str(row.reason),
      400,
    ),
  }))

  return {
    items,
    next: value.has_more === true ? str(value.next_cursor) : '',
    unavailable: num(value.unavailable_count),
  }
}

/**
 * A pid goes into a shell command: LORE's own alphabet, and nothing the CLI
 * would read as an option or a plea for help.
 */
export const isPid = (pid: string) =>
  /^[A-Za-z0-9_][A-Za-z0-9_-]{0,127}$/.test(pid) && pid !== 'help'

const FIRST = ['text', 'claim', 'name', 'description', 'match', 'reason']

export function toReview(value: unknown, pid: string): Review {
  if (!isObject(value) || str(value.pid) !== pid) {
    throw new LoreError('lore-rs reviewed a different proposal.')
  }
  let raw: unknown
  try {
    raw = JSON.parse(str(value.raw))
  } catch {
    raw = null
  }
  if (!isObject(raw)) throw new LoreError('The proposal is not readable JSON.')

  // Every key is listed under its own name, with its JSON type, so what would
  // be applied is what is shown.
  const rank = (name: string) => {
    const at = FIRST.indexOf(name)

    return at === -1 ? FIRST.length : at
  }
  let room = REVIEW_CHARS
  let clipped = false
  let altered = false
  const show = (stored: string, most: number, draw = reveal) => {
    const whole = draw(stored)
    altered ||= whole !== (draw === spell ? stored : stored.replace(/\t/g, '  '))
    clipped ||= whole.length > most

    return whole.slice(0, Math.max(0, most))
  }
  const fields: Field[] = []
  for (const name of Object.keys(raw).sort((a, b) => rank(a) - rank(b))) {
    const one = raw[name]
    const isBlock =
      typeof one === 'string' &&
      one !== '' &&
      (FIRST.includes(name) || one.includes('\n') || one.length > 60)
    const shown = show(
      isBlock ? String(one) : JSON.stringify(one),
      room,
      EXACT.includes(name) ? spell : reveal,
    )
    room -= shown.length
    fields.push({ name: show(name, 200, spell), value: shown, isBlock })
  }
  const evaluation = isObject(value.skill_evaluation)
    ? show(JSON.stringify(value.skill_evaluation, null, 1), 4000)
    : ''

  return {
    pid,
    sha256: str(value.sha256),
    complete: value.complete === true,
    clipped,
    altered,
    fields,
    evaluation,
  }
}

export function toFacts(value: unknown): Fact[] {
  return rowsOf(value).map(row => ({
    text: reveal(str(row.text)),
    source: line(str(row.source), 24),
    redacted: row.redacted === true,
  }))
}

const quote = (text: string) => `'${text.replace(/'/g, `'\\''`)}'`

// The same store and binary the panel read, wherever the command is pasted.
// Nothing is built from a path that would not show as it is.
function call(cwd: string, { bin, root, skills }: Carrier): string {
  const paths = [cwd, root, bin, skills]
  if (root === '' || paths.some(one => reveal(one) !== one)) return ''
  const store = `LORE_ROOT=${quote(root)}`
  const extra = skills === '' ? '' : ` LORE_SKILLS_DIR=${quote(skills)}`

  return `cd ${quote(cwd)} && ${store}${extra} ${quote(bin)}`
}

/** `lore-rs approve` shows the whole proposal and asks a, r or c. */
export function decideCommand(cwd: string, carrier: Carrier, pid: string) {
  const start = call(cwd, carrier)

  return start === '' || !isPid(pid) ? '' : `${start} approve ${pid}`
}

export function beliefCommand(
  cwd: string,
  carrier: Carrier,
  id: number,
  verdict: 'accept' | 'reject',
) {
  const start = call(cwd, carrier)
  if (start === '') return ''

  return verdict === 'accept'
    ? `${start} outcome ${id} --event confirmed --source user --note 'Accepted by user'`
    : `${start} belief retract ${id} --reason 'Rejected by user'`
}

export const SCOPES: readonly MemoryScope[] = ['user', 'project', 'machine']
