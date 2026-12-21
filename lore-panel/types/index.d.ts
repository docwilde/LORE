export type Tab = 'beliefs' | 'pending' | 'memory'

export type MemoryScope = 'user' | 'project' | 'machine'

export type Belief = {
  id: number
  subject: string
  claim: string
  truncated: boolean
  confidence: number
  evidenceCount: number
  recency: string
}

export type Evidence = {
  created: string
  project: string
  engine: string
  note: string
  truncated: boolean
}

export type BeliefDetail = {
  row: Belief
  claim: string
  complete: boolean
  redacted: boolean
  /** Newest first. */
  evidence: Evidence[]
  hasMoreEvidence: boolean
}

export type Proposal = {
  pid: string
  kind: string
  action: string
  scope: string
  created: string
  writer: string
  summary: string
}

export type Field = { name: string; value: string; isBlock: boolean }

export type Review = {
  pid: string
  sha256: string
  complete: boolean
  clipped: boolean
  /** The proposal holds hidden characters, drawn as escapes. */
  altered: boolean
  fields: Field[]
  /** LORE's own verdict on a staged skill, or nothing. */
  evaluation: string
}

export type Fact = { text: string; source: string; redacted: boolean }

export type Counts = {
  beliefs: number | null
  pending: number | null
  userChars: number | null
  userCap: number | null
  projectChars: number | null
  projectCap: number | null
}

/** What was read from, so a copied command acts on the same store. */
export type Carrier = { bin: string; root: string; skills: string }

export type PanelState = {
  tab: Tab
  cwd: string
  slug: string
  carrier: Carrier
  isLoading: boolean
  error: string
  notice: string
  /** A side read that failed, without blocking the view. */
  warning: string
  counts: Counts
  beliefs: { query: string; offset: number; hasMore: boolean; rows: Belief[] }
  belief: BeliefDetail | null
  pending: {
    cursor: string
    back: string[]
    next: string
    unavailable: number
    items: Proposal[]
  }
  review: Review | null
  memory: { scope: MemoryScope; facts: Fact[] }
}

declare module 'claude-code' {
  interface PluginState {
    'lore-panel': { panel: Shaped<PanelState> }
  }
}
