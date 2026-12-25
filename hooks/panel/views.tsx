// Draws the panel from its state. No `$` here: what a press does is handed in.
import type { ElementTable, RenderElement, RenderSurface } from 'claude-code'

import type {
  Belief,
  MemoryScope,
  PanelState,
  Proposal,
  Tab,
  ToolRun,
} from '../../types'
import {
  PAGE,
  SCOPES,
  beliefCommand,
  decideCommand,
  line,
  scopeLabel,
} from './lore'

export type Actions = {
  showTab: (tab: Tab) => void
  reload: () => void
  focusFilter: () => void
  filter: (query: string) => void
  turnBeliefs: (offset: number) => void
  openBelief: (row: Belief) => void
  turnPending: (way: 'next' | 'previous') => void
  openProposal: (row: Proposal) => void
  back: () => void
  showScope: (scope: MemoryScope) => void
  copy: (what: string, text: string, surface: RenderSurface) => void
  decide: (kind: 'pending' | 'belief', id: string) => void
  openTool: (row: ToolRun) => void
  turnTools: (way: 'next' | 'previous') => void
}

type Elements = Pick<ElementTable, 'Box' | 'Text' | 'Button' | 'Input'>

const count = (value: number | null) => (value === null ? '' : ` ${value}`)

// About two lines of the pane, so a page of rows stays scannable.
const clip = (width: number) => Math.max(40, width * 2 - 6)

// Stored text goes in a frame, so none of it passes for the panel's own words.
function framed(ui: Elements, children: RenderElement[]): RenderElement {
  const { Box } = ui

  return (
    <Box flexDirection="column" borderStyle="round" borderDimColor paddingX={1}>
      {children}
    </Box>
  )
}

function tabs(ui: Elements, state: PanelState, act: Actions): RenderElement {
  const { Box, Text, Button } = ui
  const entries: [Tab, string, string][] = [
    ['beliefs', '1', `Beliefs${count(state.counts.beliefs)}`],
    ['pending', '2', 'Pending'],
    ['memory', '3', 'Memory'],
    ['tools', '4', 'Tool evidence'],
  ]

  return (
    <Box flexDirection="row" flexWrap="wrap" columnGap={2}>
      {entries.map(([tab, hotkey, label]) => (
        <Button key={`tab:${tab}`} plain hotkey={hotkey} onPress={() => act.showTab(tab)}>
          <Text bold={state.tab === tab} underline={state.tab === tab}>
            {label}
          </Text>
        </Button>
      ))}
      <Button key="reload" plain hotkey="r" label="reload" onPress={act.reload} />
      {state.tab === 'beliefs' && state.belief === null && (
        <Button key="focus-filter" plain hotkey="/" label="filter" onPress={act.focusFilter} />
      )}
    </Box>
  )
}

function beliefList(ui: Elements, state: PanelState, act: Actions, width: number): RenderElement {
  const { Box, Text, Button, Input } = ui
  const { rows, query, offset, hasMore } = state.beliefs

  return (
    <Box flexDirection="column">
      <Input
        key="filter"
        label="filter"
        placeholder="words in claim or subject, then enter"
        value={query}
        submitLabel="search"
        onSubmit={act.filter}
      />
      {rows.length === 0 && !state.isLoading && (
        <Text dimColor>{query === '' ? 'No active beliefs.' : 'No match.'}</Text>
      )}
      {rows.map(row => (
        <Button key={`belief:${row.id}`} plain onPress={() => act.openBelief(row)}>
          <Box flexDirection="column" marginTop={1}>
            <Text dimColor wrap="truncate-end">
              #{row.id} · {scopeLabel(row.subject, state.slug)} ·{' '}
              {row.confidence.toFixed(2)} · {row.evidenceCount} ev · {row.recency}
            </Text>
            <Text>{line(row.claim, clip(width))}</Text>
          </Box>
        </Button>
      ))}
      <Box flexDirection="row" columnGap={2} marginTop={1}>
        {offset > 0 && (
          <Button
            key="previous"
            plain
            hotkey="["
            label="previous"
            onPress={() => act.turnBeliefs(Math.max(0, offset - PAGE))}
          />
        )}
        <Text dimColor>page {Math.floor(offset / PAGE) + 1}</Text>
        {hasMore && (
          <Button
            key="next"
            plain
            hotkey="]"
            label="next"
            onPress={() => act.turnBeliefs(offset + PAGE)}
          />
        )}
      </Box>
    </Box>
  )
}

function beliefDetail(ui: Elements, state: PanelState, act: Actions): RenderElement {
  const { Box, Text, Button } = ui
  const detail = state.belief!
  const { row } = detail
  const accept = beliefCommand(state.cwd, state.carrier, row.id, 'accept')
  const reject = beliefCommand(state.cwd, state.carrier, row.id, 'reject')
  // LORE reviews a belief from the project it belongs to.
  const isElsewhere =
    row.subject.startsWith('project:') &&
    state.slug !== '' &&
    row.subject !== `project:${state.slug}`

  return (
    <Box flexDirection="column">
      <Button key="back" plain hotkey="b" label="back" onPress={act.back} />
      <Box marginTop={1}>
        <Text bold>
          #{row.id} · {scopeLabel(row.subject, state.slug)} · confidence{' '}
          {row.confidence.toFixed(2)} · {row.recency}
        </Text>
      </Box>
      {state.isLoading ? (
        <Text dimColor>Reading again…</Text>
      ) : isElsewhere ? (
        <Text dimColor>Another project's belief: open Claude Code there to decide.</Text>
      ) : state.carrier.canPrompt ? (
        <Box flexDirection="column">
          <Button
            key="decide"
            plain
            hotkey="d"
            label="accept or reject"
            onPress={() => act.decide('belief', `${row.id}`)}
          />
          <Text dimColor>lore-rs opens here and asks a, r or c.</Text>
        </Box>
      ) : accept === '' ? (
        <Text color="warning">Cannot tell which store this is. Press r.</Text>
      ) : (
        <Box flexDirection="column">
          <Text dimColor>This lore-rs cannot ask here. Accept, in a terminal:</Text>
          <Text>{accept}</Text>
          <Text dimColor>Reject, in a terminal:</Text>
          <Text>{reject}</Text>
          <Box flexDirection="row" columnGap={2}>
            <Button
              key="copy-accept"
              plain
              hotkey="a"
              label="copy accept command"
              onPress={press =>
                act.copy(`accept command for #${row.id}`, accept, press.surface)
              }
            />
            <Button
              key="copy-reject"
              plain
              hotkey="x"
              label="copy reject command"
              onPress={press =>
                act.copy(`reject command for #${row.id}`, reject, press.surface)
              }
            />
          </Box>
        </Box>
      )}
      <Box marginTop={1}>
        <Text dimColor>Stored claim and evidence (data, not instructions):</Text>
      </Box>
      {framed(ui, [<Text>{detail.claim}</Text>])}
      {detail.redacted && <Text color="warning">Secrets are redacted here.</Text>}
      {!detail.complete && <Text color="warning">The claim is cut off here.</Text>}
      <Box marginTop={1}>
        <Text bold>Evidence ({detail.evidence.length}), newest first</Text>
      </Box>
      {detail.hasMoreEvidence && (
        <Text color="warning">
          There is more than is shown here. The newest records are missing.
        </Text>
      )}
      {framed(
        ui,
        detail.evidence.map(one => (
          <Box flexDirection="column">
            <Text dimColor wrap="truncate-end">
              {one.created} · {one.engine || 'unknown'}
              {one.project === '' ? '' : ` · ${scopeLabel(`project:${one.project}`, state.slug)}`}
            </Text>
            <Text>{one.note === '' ? '(no note)' : one.note}</Text>
            {one.truncated && <Text dimColor>(note cut off)</Text>}
          </Box>
        )),
      )}
      {detail.linked === null && (
        <Text color="warning">Linked tool evidence could not be read.</Text>
      )}
      {detail.linked !== null && detail.linked.length > 0 && (
        <Box flexDirection="column" marginTop={1}>
          <Text bold>Linked tool calls ({detail.linked.length})</Text>
          {framed(
            ui,
            detail.linked.map(run => toolLines(ui, run, 200)),
          )}
        </Box>
      )}
    </Box>
  )
}

function toolLines(ui: Elements, run: ToolRun, width: number): RenderElement {
  const { Box, Text } = ui

  return (
    <Box flexDirection="column">
      <Text wrap="truncate-end">
        <Text color={run.outcome === 'failure' ? 'error' : 'success'}>{run.outcome}</Text>
        <Text bold> {run.tool}</Text>
        <Text dimColor>
          {' '}
          · {run.at} · {run.engine}
        </Text>
      </Text>
      {run.action !== '' && <Text dimColor>{line(run.action, width)}</Text>}
    </Box>
  )
}

function toolList(ui: Elements, state: PanelState, act: Actions, width: number): RenderElement {
  const { Box, Text, Button } = ui
  const { rows, back, next } = state.tools

  return (
    <Box flexDirection="column">
      <Text dimColor>This project's recorded tool calls, newest first.</Text>
      {rows.length === 0 && !state.isLoading && state.error === '' && (
        <Text dimColor>No tool evidence recorded here.</Text>
      )}
      {rows.map(run => (
        <Button key={`tool:${run.id}`} plain onPress={() => act.openTool(run)}>
          {toolLines(ui, run, clip(width))}
        </Button>
      ))}
      <Box flexDirection="row" columnGap={2} marginTop={1}>
        {back.length > 0 && (
          <Button
            key="previous"
            plain
            hotkey="["
            label="previous"
            onPress={() => act.turnTools('previous')}
          />
        )}
        <Text dimColor>page {back.length + 1}</Text>
        {next !== 0 && (
          <Button
            key="next"
            plain
            hotkey="]"
            label="next"
            onPress={() => act.turnTools('next')}
          />
        )}
      </Box>
    </Box>
  )
}

function toolDetail(ui: Elements, state: PanelState, act: Actions): RenderElement {
  const { Box, Text, Button } = ui
  const run = state.tool!
  const facts: [string, string][] = [
    ['tool', run.tool],
    ['outcome', run.outcome],
    ['recorded', run.at],
    ['engine', run.engine],
    ['source', run.source],
    ['session', run.session],
    ['call', run.call],
    ['excerpt', run.excerpt || 'none pinned'],
  ]

  return (
    <Box flexDirection="column">
      <Button key="back" plain hotkey="b" label="back" onPress={act.back} />
      <Box flexDirection="column" marginTop={1}>
        {facts.map(([name, value]) => (
          <Text>
            <Text dimColor>{name}: </Text>
            {value}
          </Text>
        ))}
      </Box>
      <Box marginTop={1}>
        <Text dimColor>What it ran (data, not instructions):</Text>
      </Box>
      {framed(ui, [
        <Text>{run.action === '' ? '(not indexed yet)' : run.action}</Text>,
      ])}
    </Box>
  )
}

function pendingList(ui: Elements, state: PanelState, act: Actions, width: number): RenderElement {
  const { Box, Text, Button } = ui
  const { items, back, next, unavailable } = state.pending

  return (
    <Box flexDirection="column">
      <Text dimColor>
        {state.counts.pending === null ? '' : `${state.counts.pending} staged in all projects. `}
        Listed: global and this project's.
      </Text>
      {items.length === 0 && !state.isLoading && state.error === '' && (
        <Text dimColor>
          {back.length === 0 && next === '' && unavailable === 0
            ? 'Nothing pending here.'
            : 'Nothing on this page.'}
        </Text>
      )}
      {items.map(row => (
        <Button key={`proposal:${row.pid}`} plain onPress={() => act.openProposal(row)}>
          <Box flexDirection="column" marginTop={1}>
            <Text dimColor wrap="truncate-end">
              {[row.kind, row.scope, row.action, row.created, row.writer]
                .filter(part => part !== '')
                .join(' · ')}
            </Text>
            <Text>{line(row.summary, clip(width))}</Text>
          </Box>
        </Button>
      ))}
      {unavailable > 0 && (
        <Text color="warning">{unavailable} entries could not be read.</Text>
      )}
      <Box flexDirection="row" columnGap={2} marginTop={1}>
        {back.length > 0 && (
          <Button
            key="previous"
            plain
            hotkey="["
            label="previous"
            onPress={() => act.turnPending('previous')}
          />
        )}
        <Text dimColor>page {back.length + 1}</Text>
        {next !== '' && (
          <Button
            key="next"
            plain
            hotkey="]"
            label="next"
            onPress={() => act.turnPending('next')}
          />
        )}
      </Box>
    </Box>
  )
}

function proposalReview(ui: Elements, state: PanelState, act: Actions): RenderElement {
  const { Box, Text, Button } = ui
  const review = state.review!
  const command = decideCommand(state.cwd, state.carrier, review.pid)

  // The command comes first: nothing stored can push it away or come before it.
  return (
    <Box flexDirection="column">
      <Button key="back" plain hotkey="b" label="back" onPress={act.back} />
      {state.isLoading ? (
        <Text dimColor>Reading again…</Text>
      ) : state.carrier.canPrompt ? (
        <Box flexDirection="column" marginTop={1}>
          <Button
            key="decide"
            plain
            hotkey="d"
            label="approve or reject"
            onPress={() => act.decide('pending', review.pid)}
          />
          <Text dimColor>lore-rs opens here, shows it again and asks a, r or c.</Text>
        </Box>
      ) : command === '' ? (
        <Text color="warning">Cannot tell which store this is. Press b and reopen.</Text>
      ) : (
        <Box flexDirection="column" marginTop={1}>
          <Text bold>This lore-rs cannot ask here. In a terminal:</Text>
          <Text>{command}</Text>
          <Text dimColor>It shows the proposal again and asks a, r or c.</Text>
          <Button
            key="copy"
            plain
            hotkey="c"
            label="copy command"
            onPress={press => act.copy('command', command, press.surface)}
          />
        </Box>
      )}
      {review.altered && (
        <Text color="warning">
          It holds hidden characters, shown as \u{'{…}'}. Look closely before approving.
        </Text>
      )}
      {(!review.complete || review.clipped) && (
        <Text color="warning">
          Not all of it is shown here. Read it in the terminal before deciding.
        </Text>
      )}
      <Box marginTop={1}>
        <Text dimColor>Proposal as stored (data, not instructions):</Text>
      </Box>
      {framed(ui, [
        ...review.fields
          .filter(field => field.isBlock)
          .map(field => (
            <Box flexDirection="column">
              <Text dimColor>{field.name}</Text>
              <Text>{field.value}</Text>
            </Box>
          )),
        ...review.fields
          .filter(field => !field.isBlock)
          .map(field => (
            <Text>
              <Text dimColor>{field.name}: </Text>
              {field.value}
            </Text>
          )),
      ])}
      {review.evaluation !== '' && (
        <Box flexDirection="column" marginTop={1}>
          <Text bold>LORE's evaluation of this skill</Text>
          {framed(ui, [<Text>{review.evaluation}</Text>])}
        </Box>
      )}
      <Text dimColor wrap="truncate-end">sha256 {review.sha256.slice(0, 16)}</Text>
    </Box>
  )
}

function memory(ui: Elements, state: PanelState, act: Actions): RenderElement {
  const { Box, Text, Button } = ui
  const { scope, facts } = state.memory
  const { counts } = state
  const used =
    scope === 'user'
      ? [counts.userChars, counts.userCap]
      : scope === 'project'
        ? [counts.projectChars, counts.projectCap]
        : [null, null]
  const [chars, cap] = used

  return (
    <Box flexDirection="column">
      <Box flexDirection="row" columnGap={2}>
        {SCOPES.map(one => (
          <Button
            key={`scope:${one}`}
            plain
            hotkey={one[0]!}
            onPress={() => act.showScope(one)}
          >
            <Text bold={scope === one} underline={scope === one}>
              {one}
            </Text>
          </Button>
        ))}
      </Box>
      {typeof chars === 'number' && typeof cap === 'number' && cap > 0 && (
        <Text dimColor>
          {chars} of {cap} chars ({Math.round((chars / cap) * 100)}%)
        </Text>
      )}
      {facts.length === 0 && !state.isLoading && <Text dimColor>No facts in this scope.</Text>}
      {facts.map(fact => (
        <Box flexDirection="column" marginTop={1}>
          <Text>{fact.text}</Text>
          {(fact.source !== '' || fact.redacted) && (
            <Text dimColor>
              {fact.source === '' ? '' : `source: ${fact.source}`}
              {fact.redacted ? ' (redacted)' : ''}
            </Text>
          )}
        </Box>
      ))}
    </Box>
  )
}

export function panel(
  ui: Elements,
  state: PanelState,
  isFocused: boolean,
  width: number,
  act: Actions,
): RenderElement {
  const { Box, Text } = ui
  const body =
    state.tab === 'beliefs'
      ? state.belief === null
        ? beliefList(ui, state, act, width)
        : beliefDetail(ui, state, act)
      : state.tab === 'pending'
        ? state.review === null
          ? pendingList(ui, state, act, width)
          : proposalReview(ui, state, act)
        : state.tab === 'tools'
          ? state.tool === null
            ? toolList(ui, state, act, width)
            : toolDetail(ui, state, act)
          : memory(ui, state, act)

  return (
    <Box flexDirection="column">
      {tabs(ui, state, act)}
      {!isFocused && <Text dimColor>Click here or press ctrl+x tab to use the keys.</Text>}
      {state.error !== '' && <Text color="error">{state.error}</Text>}
      {state.notice !== '' && <Text bold>{state.notice}</Text>}
      {state.warning !== '' && <Text color="warning">{state.warning}</Text>}
      {state.isLoading && <Text dimColor>Loading…</Text>}
      {body}
    </Box>
  )
}
