import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, onTestFinished, vi } from 'vitest'
import { page, userEvent } from 'vitest/browser'

import { BackgroundTaskElapsedStartedAtProvider } from '#components/background-task-elapsed-context'
import { ConversationStatusBand } from '#components/conversation-status-band'
import { getConversationStatusBandState } from '#components/conversation-status-band-state'
import { MarkdownSessionLinksProvider } from '#components/markdown-message'
import { RunningTasksPanel } from '#components/running-tasks-panel'
import { SessionElapsedStartedAtProvider } from '#components/session-elapsed-context'
import {
  createReferencedItemStores,
  ReferencedItemsContext,
} from '#referenced-items'
import type { Session } from '#types'

let container: HTMLDivElement
let root: Root | null = null

const backgroundTasks = [
  {
    id: 'fixture-task-one',
    description: 'Rebuild the sample index',
    elapsedSeconds: 128,
    kind: 'background_task',
  },
  {
    id: 'fixture-task-two',
    description: 'Check the sample bundle',
    elapsedSeconds: 62,
    kind: 'background_task',
  },
] satisfies Parameters<typeof ConversationStatusBand>[0]['backgroundTasks']

const backgroundTaskDetails = [
  'Rebuild the sample index · 2m 8s',
  'Check the sample bundle · 1m 2s',
]

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.useRealTimers()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

it('uses an hourglass for the external waiting state', () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationStatusBand
        state={{ kind: 'waiting', detail: 'Waiting for the checks to finish' }}
        elapsedSeconds={0}
        activeTool={undefined}
        backgroundTasks={[]}
      />,
    )
  })

  const snapshot = () => ({
    icon: container
      .querySelector('.conversation-status-band-hourglass')
      ?.classList.contains('lucide-hourglass'),
    label: container.querySelector('.conversation-status-band-label')
      ?.textContent,
    detail: container.querySelector('.conversation-status-band-inline-detail')
      ?.textContent,
  })

  expect(snapshot()).toEqual({
    icon: true,
    label: 'Waiting',
    detail: 'Waiting for the checks to finish',
  })
})

const sampleTask = {
  id: 'fixture-task',
  description: 'Check the sample build',
  elapsedSeconds: 1,
  kind: 'background_task' as const,
}
const sampleSubagent = {
  id: 'fixture-subagent',
  description: 'Survey the sample retry rules',
  elapsedSeconds: 1,
  kind: 'subagent' as const,
}

it.each([
  {
    name: 'one kind of work on a desktop',
    width: 760,
    isMobile: false,
    backgroundTasks: [sampleTask],
    expected: { iconWidth: '14', dot: false, indent: '46px' },
  },
  {
    name: 'one kind of work on a phone',
    width: 390,
    isMobile: true,
    backgroundTasks: [sampleTask],
    expected: { iconWidth: '16', dot: false, indent: '36px' },
  },
  {
    name: 'tasks and subagents on a desktop',
    width: 760,
    isMobile: false,
    backgroundTasks: [sampleTask, sampleSubagent],
    expected: { iconWidth: '14', dot: false, indent: '46px' },
  },
  {
    name: 'tasks and subagents on a phone',
    width: 390,
    isMobile: true,
    backgroundTasks: [sampleTask, sampleSubagent],
    expected: { iconWidth: '16', dot: false, indent: '36px' },
  },
])(
  'marks and indents the background tasks band for $name',
  async ({ width, isMobile, backgroundTasks, expected }) => {
    const { innerWidth, innerHeight } = window
    onTestFinished(() => page.viewport(innerWidth, innerHeight))
    await page.viewport(width, 844)
    container.style.width = `${String(width)}px`
    container.style.setProperty('--font-mono', 'monospace')
    root = createRoot(container)
    act(() => {
      root?.render(
        <ConversationStatusBand
          state={{ kind: 'background-tasks', detail: null }}
          elapsedSeconds={0}
          activeTool={undefined}
          backgroundTasks={backgroundTasks}
          isMobile={isMobile}
          defaultExpanded
        />,
      )
    })
    const details = container.querySelector(
      '[aria-label="Full status details"]',
    )
    if (details === null) throw new Error('The details were not rendered')

    const snapshot = () => ({
      iconWidth: container
        .querySelector('.conversation-status-band-hourglass')
        ?.getAttribute('width'),
      dot: container.querySelector('.conversation-status-band-dot') !== null,
      indent: getComputedStyle(details).paddingLeft,
    })
    expect(snapshot()).toEqual(expected)
  },
)

it('updates compacting elapsed time and keeps the estimate after it is exceeded', async () => {
  vi.useFakeTimers()
  vi.setSystemTime(new Date('2030-05-02T14:00:59.000Z'))
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationStatusBand
        state={{
          kind: 'compacting',
          detail: null,
          startedAt: '2030-05-02T14:00:00.000Z',
          estimateSeconds: 60,
        }}
        elapsedSeconds={0}
        activeTool={undefined}
        backgroundTasks={[]}
      />,
    )
  })
  const snapshot = () => ({
    elapsed: container.querySelector('.conversation-status-band-label')
      ?.textContent,
    estimate: container.querySelector(
      '.conversation-status-band-compacting-estimate',
    )?.textContent,
  })
  const before = snapshot()
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2_000)
  })

  const elapsedSnapshot = () => ({ before, after: snapshot() })
  expect(elapsedSnapshot()).toEqual({
    before: { elapsed: 'Compacting · 59s', estimate: '/ ~1m' },
    after: { elapsed: 'Compacting · 1m 1s', estimate: '/ ~1m' },
  })
})

it.each([
  { elapsedSeconds: 20, estimateSeconds: 20, expected: '/ ~1m' },
  { elapsedSeconds: 61, estimateSeconds: 61, expected: '/ ~1m' },
  { elapsedSeconds: 100, estimateSeconds: 100, expected: '/ ~2m' },
])(
  'rounds a $estimateSeconds-second estimate to $expected',
  ({ elapsedSeconds, estimateSeconds, expected }) => {
    vi.useFakeTimers()
    vi.setSystemTime(new Date('2030-05-02T14:14:00.000Z'))
    const startedAt = new Date(
      Date.now() - elapsedSeconds * 1_000,
    ).toISOString()
    root = createRoot(container)
    act(() => {
      root?.render(
        <ConversationStatusBand
          state={{
            kind: 'compacting',
            detail: null,
            startedAt,
            estimateSeconds,
          }}
          elapsedSeconds={0}
          activeTool={undefined}
          backgroundTasks={[]}
        />,
      )
    })

    expect(
      container.querySelector('.conversation-status-band-compacting-estimate')
        ?.textContent,
    ).toBe(expected)
  },
)

it.each([
  { width: 760, isMobile: false, expected: '132px' },
  { width: 390, isMobile: true, expected: '142px' },
])(
  'keeps the compacting estimate aligned at $width px',
  async ({ width, isMobile, expected }) => {
    const { innerWidth, innerHeight } = window
    onTestFinished(() => page.viewport(innerWidth, innerHeight))
    await page.viewport(width, 844)
    container.style.width = `${String(width)}px`
    root = createRoot(container)
    act(() => {
      root?.render(
        <ConversationStatusBand
          state={{
            kind: 'compacting',
            detail: null,
            startedAt: '2099-01-01T00:00:00.000Z',
            estimateSeconds: 120,
          }}
          elapsedSeconds={0}
          activeTool={undefined}
          backgroundTasks={[]}
          isMobile={isMobile}
        />,
      )
    })
    const label = container.querySelector('.conversation-status-band-label')
    if (label === null) throw new Error('The compacting label was not rendered')
    const estimate = container.querySelector(
      '.conversation-status-band-compacting-estimate',
    )

    const layoutSnapshot = () => ({
      minWidth: getComputedStyle(label).minWidth,
      numericStyle: getComputedStyle(label).fontVariantNumeric,
      estimate: estimate?.textContent,
      estimateUsesLabelFont:
        estimate !== null &&
        getComputedStyle(estimate).fontFamily ===
          getComputedStyle(label).fontFamily,
    })
    expect(layoutSnapshot()).toEqual({
      minWidth: expected,
      numericStyle: 'tabular-nums',
      estimate: '/ ~2m',
      estimateUsesLabelFont: true,
    })
  },
)

it('updates the working elapsed label from the shared clock', async () => {
  vi.useFakeTimers()
  vi.setSystemTime(new Date('2026-11-10T00:00:00.000Z'))
  const startedAt = Date.now()
  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionElapsedStartedAtProvider value={startedAt}>
        <ConversationStatusBand
          state={{ kind: 'working', detail: null }}
          elapsedSeconds={92}
          activeTool={undefined}
          backgroundTasks={[]}
        />
      </SessionElapsedStartedAtProvider>,
    )
  })
  const before =
    container.querySelector('.conversation-status-band-label')?.textContent ??
    null

  await act(async () => {
    await vi.advanceTimersByTimeAsync(1_000)
  })

  const snapshot = () => ({
    before,
    after:
      container.querySelector('.conversation-status-band-label')?.textContent ??
      null,
  })
  expect(snapshot()).toEqual({
    before: 'Working · 1m 32s',
    after: 'Working · 1m 33s',
  })
})

it('updates background task elapsed labels from the shared clock', async () => {
  vi.useFakeTimers()
  vi.setSystemTime(new Date('2026-11-10T00:00:00.000Z'))
  const startedAt = Date.now()
  root = createRoot(container)
  act(() => {
    root?.render(
      <BackgroundTaskElapsedStartedAtProvider value={startedAt}>
        <ConversationStatusBand
          state={{ kind: 'background-tasks', detail: null }}
          elapsedSeconds={0}
          activeTool={undefined}
          backgroundTasks={backgroundTasks}
          defaultExpanded
        />
      </BackgroundTaskElapsedStartedAtProvider>,
    )
  })
  const before = Array.from(
    container.querySelectorAll('.conversation-status-band-expanded p'),
    (detail) => detail.textContent,
  )

  await act(async () => {
    await vi.advanceTimersByTimeAsync(1_000)
  })

  const snapshot = () => ({
    before,
    after: Array.from(
      container.querySelectorAll('.conversation-status-band-expanded p'),
      (detail) => detail.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    before: backgroundTaskDetails,
    after: [
      'Rebuild the sample index · 2m 9s',
      'Check the sample bundle · 1m 3s',
    ],
  })
})

it('updates running task elapsed labels from the shared clock', async () => {
  vi.useFakeTimers()
  vi.setSystemTime(new Date('2026-11-10T00:00:00.000Z'))
  const startedAt = Date.now()
  root = createRoot(container)
  act(() => {
    root?.render(
      <BackgroundTaskElapsedStartedAtProvider value={startedAt}>
        <RunningTasksPanel
          sessionId="fixture-session"
          tasks={[
            {
              id: 'fixture-subagent',
              description: 'Review the sample change',
              elapsedSeconds: 31,
              kind: 'subagent',
            },
            {
              id: 'fixture-background-task',
              description: 'Build the sample bundle',
              elapsedSeconds: 61,
              kind: 'background_task',
            },
          ]}
          openTaskId={null}
          onToggleTask={() => undefined}
        />
      </BackgroundTaskElapsedStartedAtProvider>,
    )
  })
  const before = Array.from(
    container.querySelectorAll('.running-tasks-panel .session-info-row-meta'),
    (label) => label.textContent,
  )

  await act(async () => {
    await vi.advanceTimersByTimeAsync(1_000)
  })

  const snapshot = () => ({
    before,
    after: Array.from(
      container.querySelectorAll('.running-tasks-panel .session-info-row-meta'),
      (label) => label.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    before: ['31s', '1m 1s'],
    after: ['32s', '1m 2s'],
  })
})

it('expands to every background task when the compact row is pressed', async () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationStatusBand
        state={{ kind: 'background-tasks', detail: 'Rebuild the sample index' }}
        elapsedSeconds={92}
        activeTool={undefined}
        backgroundTasks={backgroundTasks}
      />,
    )
  })

  const toggle = container.querySelector<HTMLButtonElement>(
    '.conversation-status-band-toggle',
  )
  if (toggle === null) throw new Error('The status row was not rendered')
  const snapshot = () => ({
    expanded: toggle.getAttribute('aria-expanded'),
    details: Array.from(
      container.querySelectorAll('.conversation-status-band-expanded p'),
      (detail) => detail.textContent,
    ),
    chevron: container.querySelector('.conversation-status-band-chevron')
      ?.textContent,
  })

  expect(snapshot()).toEqual({
    expanded: 'false',
    details: [],
    chevron: '▸',
  })
  await act(async () => userEvent.click(toggle))
  expect(snapshot()).toEqual({
    expanded: 'true',
    details: backgroundTaskDetails,
    chevron: '▾',
  })
})

it.each([
  {
    name: 'collapsed',
    state: { kind: 'working', detail: null } as const,
    defaultExpanded: false,
    chevron: '▸',
  },
  {
    name: 'expanded',
    state: { kind: 'working', detail: null } as const,
    defaultExpanded: true,
    chevron: '▾',
  },
  {
    name: 'card shortcut',
    state: { kind: 'question', detail: null } as const,
    defaultExpanded: false,
    chevron: '↑',
  },
])(
  'aligns the empty-detail $name status row at both edges',
  ({ state, defaultExpanded, chevron }) => {
    container.style.width = '760px'
    root = createRoot(container)
    act(() => {
      root?.render(
        <ConversationStatusBand
          state={state}
          elapsedSeconds={6}
          activeTool={undefined}
          backgroundTasks={[]}
          defaultExpanded={defaultExpanded}
        />,
      )
    })

    const row = container.querySelector<HTMLElement>(
      '.conversation-status-band-row',
    )
    const dot = container.querySelector<HTMLElement>(
      '.conversation-status-band-dot',
    )
    const label = container.querySelector<HTMLElement>(
      '.conversation-status-band-label',
    )
    const arrow = container.querySelector<HTMLElement>(
      '.conversation-status-band-chevron',
    )
    if (row === null || dot === null || label === null || arrow === null) {
      throw new Error('The status row was not rendered')
    }

    const getAlignment = () => {
      const rowRect = row.getBoundingClientRect()
      const dotRect = dot.getBoundingClientRect()
      const labelRect = label.getBoundingClientRect()
      const arrowRect = arrow.getBoundingClientRect()
      const style = getComputedStyle(row)

      return {
        dotStartsAtContentEdge:
          Math.abs(
            dotRect.left - rowRect.left - Number.parseFloat(style.paddingLeft),
          ) < 1,
        labelFollowsDot: labelRect.left >= dotRect.right,
        chevronAtContentEnd:
          Math.abs(
            rowRect.right -
              Number.parseFloat(style.paddingRight) -
              arrowRect.right,
          ) < 1,
        chevron: arrow.textContent,
      }
    }
    expect(getAlignment()).toEqual({
      dotStartsAtContentEdge: true,
      labelFollowsDot: true,
      chevronAtContentEnd: true,
      chevron,
    })
  },
)

it.each([
  {
    kind: 'working' as const,
    state: { kind: 'working', detail: null } as const,
    activeTool: {
      tool: 'exec',
      target: 'cargo test --package fictional -- --show-output',
    },
    leadingDetail: 'Bash  cargo test --package fictional -- --show-output',
  },
])(
  'shows all background tasks after expanding a $kind status row',
  async ({ state, activeTool, leadingDetail }) => {
    root = createRoot(container)
    act(() => {
      root?.render(
        <ConversationStatusBand
          state={state}
          elapsedSeconds={92}
          activeTool={activeTool}
          backgroundTasks={backgroundTasks}
        />,
      )
    })

    const toggle = container.querySelector<HTMLButtonElement>(
      '.conversation-status-band-toggle',
    )
    if (toggle === null) throw new Error('The status row was not rendered')
    await act(async () => userEvent.click(toggle))

    const snapshot = () => ({
      expanded: toggle.getAttribute('aria-expanded'),
      details: Array.from(
        container.querySelectorAll('.conversation-status-band-expanded p'),
        (detail) => detail.textContent,
      ),
    })
    expect(snapshot()).toEqual({
      expanded: 'true',
      details: [leadingDetail, ...backgroundTaskDetails],
    })
  },
)

it('opens compacting only to the grouped running work', async () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationStatusBand
        state={{
          kind: 'compacting',
          detail: null,
          startedAt: '2030-05-02T14:12:28.000Z',
        }}
        elapsedSeconds={92}
        activeTool={undefined}
        backgroundTasks={[
          ...backgroundTasks,
          {
            id: 'fixture-subagent',
            description: 'Survey the sample retry rules',
            elapsedSeconds: 150,
            kind: 'subagent',
          },
        ]}
      />,
    )
  })

  const toggle = container.querySelector<HTMLButtonElement>(
    '.conversation-status-band-toggle',
  )
  if (toggle === null) throw new Error('The compacting row was not rendered')
  const closed = {
    counts: container.querySelector('.conversation-status-band-counts')
      ?.textContent,
    chevron: container.querySelector('.conversation-status-band-chevron')
      ?.textContent,
  }
  await act(async () => userEvent.click(toggle))

  const expandedSnapshot = () => ({
    closed,
    expanded: toggle.getAttribute('aria-expanded'),
    lead: container.querySelector('.conversation-status-band-running-lead')
      ?.textContent,
    groups: Array.from(
      container.querySelectorAll('.conversation-status-band-running-heading'),
      (heading) => heading.textContent,
    ),
    tasks: Array.from(
      container.querySelectorAll('.conversation-status-band-running-work li'),
      (item) => item.textContent,
    ),
  })
  expect(expandedSnapshot()).toEqual({
    closed: { counts: undefined, chevron: '▸' },
    expanded: 'true',
    lead: undefined,
    groups: ['Background tasks (2)', 'Subagents (1)'],
    tasks: [
      'Rebuild the sample index·2m 8s',
      'Check the sample bundle·1m 2s',
      'Survey the sample retry rules·2m 30s',
    ],
  })
})

it('does not make a compacting row expandable when no work remains', () => {
  vi.useFakeTimers()
  vi.setSystemTime(new Date('2030-05-02T14:14:00.000Z'))
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationStatusBand
        state={{
          kind: 'compacting',
          detail: null,
          startedAt: '2030-05-02T14:12:28.000Z',
        }}
        elapsedSeconds={92}
        activeTool={undefined}
        backgroundTasks={[]}
      />,
    )
  })

  const compactingSnapshot = () => ({
    label: container.querySelector('.conversation-status-band-label')
      ?.textContent,
    estimate: container.querySelector(
      '.conversation-status-band-compacting-estimate',
    )?.textContent,
    toggle: container.querySelector('.conversation-status-band-toggle'),
    chevron: container.querySelector('.conversation-status-band-chevron'),
    counts: container.querySelector('.conversation-status-band-counts'),
  })
  expect(compactingSnapshot()).toEqual({
    label: 'Compacting · 1m 32s',
    estimate: '',
    toggle: null,
    chevron: null,
    counts: null,
  })
})

it('hides an expanded panel when a working row becomes unexpandable compaction', () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationStatusBand
        state={{ kind: 'working', detail: null }}
        elapsedSeconds={0}
        activeTool={undefined}
        backgroundTasks={[]}
        defaultExpanded
      />,
    )
  })
  act(() => {
    root?.render(
      <ConversationStatusBand
        state={{
          kind: 'compacting',
          detail: null,
          startedAt: '2030-05-02T14:12:28.000Z',
        }}
        elapsedSeconds={0}
        activeTool={undefined}
        backgroundTasks={[]}
      />,
    )
  })

  const snapshot = () => ({
    toggle: container.querySelector('.conversation-status-band-toggle'),
    expandedPanel: container.querySelector(
      '.conversation-status-band-expanded',
    ),
  })
  expect(snapshot()).toEqual({ toggle: null, expandedPanel: null })
})

it.each([
  {
    kind: 'question' as const,
    detail: 'Which cache window should be used?',
  },
  {
    kind: 'permission' as const,
    detail: 'Bash  cargo run --package fictional',
  },
])(
  'keeps background tasks available from the $kind card shortcut',
  async ({ kind, detail }) => {
    const onReturnToCard = vi.fn()
    root = createRoot(container)
    act(() => {
      root?.render(
        <ConversationStatusBand
          state={{ kind, detail }}
          elapsedSeconds={0}
          activeTool={undefined}
          backgroundTasks={backgroundTasks}
          isMobile
          onReturnToCard={onReturnToCard}
        />,
      )
    })

    const toggle = container.querySelector<HTMLButtonElement>(
      '.conversation-status-band-toggle',
    )
    const summary = container.querySelector<HTMLElement>(
      '.conversation-status-band-tasks summary',
    )
    if (toggle === null || summary === null) {
      throw new Error('The status row or task disclosure was not rendered')
    }
    await act(async () => userEvent.click(toggle))
    await act(async () => userEvent.click(summary))

    const disclosure = container.querySelector<HTMLDetailsElement>(
      '.conversation-status-band-tasks',
    )
    const band = container.querySelector<HTMLElement>(
      '.conversation-status-band',
    )
    const snapshot = () => ({
      statusLabel: container.querySelector('.conversation-status-band-label')
        ?.textContent,
      arrow: container.querySelector('.conversation-status-band-chevron')
        ?.textContent,
      returnCalls: onReturnToCard.mock.calls,
      taskDisclosureOpen: disclosure?.open,
      tasks: Array.from(
        container.querySelectorAll('.conversation-status-band-tasks li'),
        (item) => item.textContent,
      ),
      bandHeight: Math.round(band?.getBoundingClientRect().height ?? 0),
    })
    expect(snapshot()).toEqual({
      statusLabel: kind === 'question' ? 'Question' : 'Permission',
      arrow: '↑',
      returnCalls: [[]],
      taskDisclosureOpen: true,
      tasks: ['Rebuild the sample index2m 8s', 'Check the sample bundle1m 2s'],
      bandHeight: 44,
    })
  },
)

it('opens the draft review panel from the review band', async () => {
  const onOpenDrafts = vi.fn()
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationStatusBand
        state={{
          kind: 'draft-review',
          detail: '2 drafts · Issue comment, PR draft',
        }}
        elapsedSeconds={0}
        activeTool={undefined}
        backgroundTasks={[]}
        onOpenDrafts={onOpenDrafts}
      />,
    )
  })

  const button = container.querySelector<HTMLButtonElement>(
    '.conversation-status-band-review',
  )
  if (button === null)
    throw new Error('The draft review button was not rendered')
  await act(async () => userEvent.click(button))

  const snapshot = () => ({
    text: button.textContent,
    calls: onOpenDrafts.mock.calls.length,
  })
  expect(snapshot()).toEqual({ text: 'Open drafts →', calls: 1 })
})

it('shows the full active-tool command after the compact row is pressed', async () => {
  const activeToolDetail =
    'Bash  cargo test --package fictional -- --show-output'
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationStatusBand
        state={{ kind: 'working', detail: null }}
        elapsedSeconds={92}
        activeTool={{
          tool: 'exec',
          target: 'cargo test --package fictional -- --show-output',
        }}
        backgroundTasks={[]}
      />,
    )
  })

  const toggle = container.querySelector<HTMLButtonElement>(
    '.conversation-status-band-toggle',
  )
  if (toggle === null) throw new Error('The status row was not rendered')
  await act(async () => userEvent.click(toggle))

  const snapshot = () => ({
    expanded: toggle.getAttribute('aria-expanded'),
    detail: container.querySelector('.conversation-status-band-expanded p')
      ?.textContent,
  })
  expect(snapshot()).toEqual({ expanded: 'true', detail: activeToolDetail })
})

it.each([
  {
    kind: 'question' as const,
    detail: 'Which cache window should be used?',
  },
  {
    kind: 'permission' as const,
    detail: 'Bash  cargo run --package fictional',
  },
])(
  'returns from the $kind row to its conversation card',
  async ({ kind, detail }) => {
    const onReturnToCard = vi.fn()
    root = createRoot(container)
    act(() => {
      root?.render(
        <ConversationStatusBand
          state={{ kind, detail }}
          elapsedSeconds={0}
          activeTool={undefined}
          backgroundTasks={[]}
          onReturnToCard={onReturnToCard}
        />,
      )
    })

    const toggle = container.querySelector<HTMLButtonElement>(
      '.conversation-status-band-toggle',
    )
    if (toggle === null) throw new Error('The status row was not rendered')
    await act(async () => userEvent.click(toggle))

    const snapshot = () => ({
      label: container.querySelector('.conversation-status-band-label')
        ?.textContent,
      detail: container.querySelector('.conversation-status-band-inline-detail')
        ?.textContent,
      arrow: container.querySelector('.conversation-status-band-chevron')
        ?.textContent,
      expanded: toggle.getAttribute('aria-expanded'),
      returnCalls: onReturnToCard.mock.calls,
    })
    expect(snapshot()).toEqual({
      label: kind === 'question' ? 'Question' : 'Permission',
      detail,
      arrow: '↑',
      expanded: null,
      returnCalls: [[]],
    })
  },
)

it.each([
  {
    name: 'waiting',
    state: { kind: 'waiting', detail: 'Check https://example.com/a' } as const,
    backgroundTasks: [],
    expanded: { before: 'false', after: 'true' },
    returnCalls: [],
  },
  {
    name: 'question',
    state: { kind: 'question', detail: 'Check https://example.com/a' } as const,
    backgroundTasks: [],
    expanded: { before: null, after: null },
    returnCalls: [[]],
  },
  {
    name: 'plan',
    state: { kind: 'plan', detail: 'Check https://example.com/a' } as const,
    backgroundTasks: [],
    expanded: { before: null, after: null },
    returnCalls: [[]],
  },
  {
    name: 'background tasks',
    state: { kind: 'background-tasks', detail: null } as const,
    backgroundTasks: [
      {
        id: 'fixture-task-one',
        description: 'Check https://example.com/a',
        elapsedSeconds: 1,
        kind: 'background_task' as const,
      },
    ],
    expanded: { before: 'false', after: 'true' },
    returnCalls: [],
  },
])(
  'keeps a link in the $name text apart from the row button',
  async ({ state, backgroundTasks, expanded, returnCalls }) => {
    const onReturnToCard = vi.fn()
    root = createRoot(container)
    act(() => {
      root?.render(
        <ConversationStatusBand
          state={state}
          elapsedSeconds={0}
          activeTool={undefined}
          backgroundTasks={backgroundTasks}
          onReturnToCard={onReturnToCard}
        />,
      )
    })
    const toggle = container.querySelector<HTMLButtonElement>(
      '.conversation-status-band-toggle',
    )
    const link = container.querySelector('a')
    if (toggle === null || link === null) {
      throw new Error('The status row or its link was not rendered')
    }
    // Keeps the click from opening a page.
    link.addEventListener('click', (event) => {
      event.preventDefault()
    })

    const snapshot = () => ({
      linkInButton: toggle.contains(link),
      expanded: toggle.getAttribute('aria-expanded'),
      returnCalls: [...onReturnToCard.mock.calls],
    })
    await act(async () => userEvent.click(link))
    const afterLink = snapshot()
    const toggleRect = toggle.getBoundingClientRect()
    const labelRect = container
      .querySelector('.conversation-status-band-label')
      ?.getBoundingClientRect()
    if (labelRect === undefined) throw new Error('The label was not rendered')
    // Fails unless the button, not the label, is what a press there hits.
    await act(async () =>
      userEvent.click(toggle, {
        position: {
          x: labelRect.left - toggleRect.left + 2,
          y: labelRect.top - toggleRect.top + 2,
        },
      }),
    )

    const afterRow = snapshot()
    const results = () => ({ afterLink, afterRow })

    expect(results()).toEqual({
      afterLink: {
        linkInButton: false,
        expanded: expanded.before,
        returnCalls: [],
      },
      afterRow: {
        linkInButton: false,
        expanded: expanded.after,
        returnCalls,
      },
    })
  },
)

it.each([
  {
    name: 'permission',
    state: {
      kind: 'permission',
      detail: 'Bash  rm **/*.log https://example.com/a',
    } as const,
    activeTool: undefined,
    detail: 'Bash  rm **/*.log https://example.com/a',
  },
  {
    name: 'working',
    state: { kind: 'working', detail: null } as const,
    activeTool: {
      tool: 'exec',
      target: 'cat __init__.py https://example.com/a',
    },
    detail: 'Bash  cat __init__.py https://example.com/a',
  },
])('shows the $name command as written', ({ state, activeTool, detail }) => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationStatusBand
        state={state}
        elapsedSeconds={0}
        activeTool={activeTool}
        backgroundTasks={[]}
      />,
    )
  })

  const snapshot = () => ({
    detail: container.querySelector('.conversation-status-band-inline-detail')
      ?.textContent,
    links: container.querySelectorAll('a').length,
  })
  expect(snapshot()).toEqual({ detail, links: 0 })
})

it.each([
  {
    name: 'waiting',
    state: { kind: 'waiting', detail: 'Check https://example.com/a' } as const,
    backgroundTasks: [],
  },
  {
    name: 'background tasks',
    state: { kind: 'background-tasks', detail: null } as const,
    backgroundTasks: [
      {
        id: 'fixture-task-one',
        description: 'Check https://example.com/a',
        elapsedSeconds: 1,
        kind: 'background_task' as const,
      },
    ],
  },
])(
  'keeps a link in the full $name text pressable',
  async ({ state, backgroundTasks }) => {
    root = createRoot(container)
    act(() => {
      root?.render(
        <ConversationStatusBand
          state={state}
          elapsedSeconds={0}
          activeTool={undefined}
          backgroundTasks={backgroundTasks}
          defaultExpanded
        />,
      )
    })
    const link = container.querySelector('.conversation-status-band-expanded a')
    if (link === null) throw new Error('The full text has no link')
    // Keeps the click from opening a page.
    link.addEventListener('click', (event) => {
      event.preventDefault()
    })
    await act(async () => userEvent.click(link))

    const snapshot = () => ({
      href: link.getAttribute('href'),
      expanded: container
        .querySelector('.conversation-status-band-toggle')
        ?.getAttribute('aria-expanded'),
    })
    expect(snapshot()).toEqual({
      href: 'https://example.com/a',
      expanded: 'true',
    })
  },
)

it.each([
  {
    name: 'a proposal of the session of the band',
    detail: 'Waiting for proposal-4',
    answer: {
      cards: {
        found: [
          {
            reference: 'fixture-session/proposal-4',
            title: 'Choose the sample limit',
            state: 'waiting',
            options: [],
          },
        ],
        failed: [],
      },
    },
    link: {
      href: '?session=fixture-session&message=proposal-4',
      text: 'proposal-4Choose the sample limit',
    },
  },
  {
    name: 'a GitHub pull request',
    detail: 'Waiting for example/service#12',
    answer: {
      github: {
        found: [
          {
            reference: 'example/service#12',
            title: 'Bundle the sample retries',
            kind: 'pull_request',
            state: 'open',
          },
        ],
        failed: [],
      },
    },
    link: {
      href: 'https://github.com/example/service/issues/12',
      text: 'example/service#12Bundle the sample retries',
    },
  },
])('links $name named in the text', async ({ detail, answer, link }) => {
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>(() =>
      Promise.resolve(new Response(JSON.stringify(answer))),
    ),
  )
  root = createRoot(container)
  act(() => {
    root?.render(
      <ReferencedItemsContext.Provider value={createReferencedItemStores()}>
        <MarkdownSessionLinksProvider sessions={[]}>
          <ConversationStatusBand
            state={{ kind: 'waiting', detail }}
            elapsedSeconds={0}
            sessionId="fixture-session"
            activeTool={undefined}
            backgroundTasks={[]}
          />
        </MarkdownSessionLinksProvider>
      </ReferencedItemsContext.Provider>,
    )
  })
  // Lets the lookup answer and React render what it says.
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 50))
  })

  const links = () =>
    Array.from(container.querySelectorAll('a'), (anchor) => ({
      href: anchor.getAttribute('href'),
      text: anchor.textContent,
    }))
  expect(links()).toEqual([link])
})

it('keeps the row on one line when the text has line breaks', () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationStatusBand
        state={{
          kind: 'waiting',
          detail: 'first<br>second  \nthird\\\nfourth',
        }}
        elapsedSeconds={0}
        activeTool={undefined}
        backgroundTasks={[]}
        isMobile
      />,
    )
  })

  const rowHeight = () =>
    Math.round(
      container
        .querySelector('.conversation-status-band-row')
        ?.getBoundingClientRect().height ?? 0,
    )
  expect(rowHeight()).toBe(43)
})

it('links the next waited target and lists all of them when opened', async () => {
  const pending = {
    id: 'fixture-pull-request',
    kind: 'github_pull_request' as const,
    reference: 'https://github.com/example/service/pull/12',
    title: 'Bundle the sample retries',
    url: 'https://github.com/example/service/pull/12',
    state: 'waiting' as const,
  }
  const done = {
    id: 'fixture-task',
    kind: 'tq_task' as const,
    reference: '34',
    title: 'Read the sample retry limit',
    url: null,
    state: 'resolved' as const,
  }
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationStatusBand
        state={{ kind: 'waiting', detail: null, targets: [done, pending] }}
        elapsedSeconds={0}
        activeTool={undefined}
        backgroundTasks={[]}
      />,
    )
  })
  const snapshot = () => ({
    text: container.textContent,
    links: Array.from(container.querySelectorAll('a'), (link) => ({
      href: link.getAttribute('href'),
      target: link.getAttribute('target'),
    })),
  })
  const pendingLink = {
    href: 'https://github.com/example/service/pull/12',
    target: '_blank',
  }
  expect(snapshot()).toEqual({
    text: 'Waiting·1 of 2 done·Resumes automaticallyexample/service#12 Bundle the sample retries▸',
    links: [pendingLink],
  })

  await act(async () => {
    await userEvent.click(
      page.getByRole('button', {
        name: 'Show everything this session waits for',
      }),
    )
  })

  expect(snapshot()).toEqual({
    text: 'Waiting·1 of 2 done·Resumes automatically▾tq-34 Read the sample retry limit·Completedexample/service#12 Bundle the sample retries·Waiting for merge',
    links: [
      { href: 'https://tq.fohte.net/tasks/fixture-task', target: '_blank' },
      pendingLink,
    ],
  })
})

const settledPullRequest = {
  id: 'fixture-pull-request',
  kind: 'github_pull_request' as const,
  reference: 'https://github.com/example/service/pull/12',
  title: 'Bundle the sample retries',
  url: 'https://github.com/example/service/pull/12',
  state: 'resolved' as const,
  condition: 'merged' as const,
}
const pullRequestLink = 'example/service#12 Bundle the sample retries'

it.each([
  {
    name: 'a merged pull request',
    targets: [settledPullRequest],
    text: `Merged·Resuming automatically${pullRequestLink}`,
    icon: 'lucide lucide-check is-done',
    states: ['Merged'],
  },
  {
    name: 'a pull request with changes requested',
    targets: [
      { ...settledPullRequest, condition: 'changes_requested' as const },
    ],
    text: `Changes requested·Resuming automatically${pullRequestLink}`,
    icon: 'lucide lucide-diff is-failed',
    states: ['Open'],
  },
  {
    name: 'a pull request closed without merging',
    targets: [{ ...settledPullRequest, state: 'failed' as const }],
    text: `Closed without merging·Resuming automatically${pullRequestLink}`,
    icon: 'lucide lucide-x is-failed',
    states: ['Closed'],
  },
  {
    name: 'a pull request that was not found',
    targets: [
      {
        ...settledPullRequest,
        state: 'failed' as const,
        condition: 'not_found' as const,
      },
    ],
    text: `Not found·Resuming automatically${pullRequestLink}`,
    icon: 'lucide lucide-x is-failed',
    states: ['GitHub'],
  },
  {
    name: 'a closed issue',
    targets: [
      {
        id: 'fixture-issue',
        kind: 'github_issue' as const,
        reference: 'https://github.com/example/service/issues/5',
        title: 'Sample retries never stop',
        url: 'https://github.com/example/service/issues/5',
        state: 'resolved' as const,
      },
    ],
    text: 'Closed·Resuming automaticallyexample/service#5 Sample retries never stop',
    icon: 'lucide lucide-check is-done',
    states: ['Closed'],
  },
  {
    name: 'two settled targets of which the second failed',
    targets: [
      settledPullRequest,
      {
        id: 'fixture-task',
        kind: 'tq_task' as const,
        reference: '34',
        title: 'Read the sample retry limit',
        url: null,
        state: 'failed' as const,
      },
    ],
    text: '2 of 2 done·Resuming automaticallytq-34 Read the sample retry limit+1▸',
    icon: 'lucide lucide-x is-failed',
    states: ['tq task'],
  },
  {
    name: 'a failure while another target is still waited on',
    targets: [
      { ...settledPullRequest, state: 'failed' as const },
      {
        id: 'fixture-task',
        kind: 'tq_task' as const,
        reference: '34',
        title: 'Read the sample retry limit',
        url: null,
        state: 'waiting' as const,
      },
    ],
    text: 'Waiting·1 of 2 done·Resumes automaticallytq-34 Read the sample retry limit▸',
    icon: 'lucide lucide-hourglass',
    states: ['To do'],
  },
])('shows the result of $name', ({ targets, text, icon, states }) => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationStatusBand
        state={{ kind: 'waiting', detail: null, targets }}
        elapsedSeconds={0}
        activeTool={undefined}
        backgroundTasks={[]}
      />,
    )
  })

  const snapshot = () => ({
    text: container.textContent,
    icon: container
      .querySelector('.waiting-targets-band-head svg')
      ?.getAttribute('class'),
    states: Array.from(container.querySelectorAll('a svg'), (svg) =>
      svg.getAttribute('aria-label'),
    ),
  })
  expect(snapshot()).toEqual({ text, icon, states })
})

const completedTask = {
  id: 'fixture-task',
  kind: 'tq_task' as const,
  reference: '34',
  title: 'Read the sample retry limit',
  url: null,
  state: 'resolved' as const,
}
const closedPullRequest = { ...settledPullRequest, state: 'failed' as const }
const linkClass = 'reference-link waiting-targets-band-link'

it.each([
  {
    name: 'one failed target',
    targets: [closedPullRequest],
    isMobile: false,
    defaultExpanded: false,
    expected: {
      text: `Closed without merging·Resuming automatically${pullRequestLink}`,
      labelClass: 'is-failed',
      linkClasses: [linkClass],
      waitClasses: [],
    },
  },
  {
    name: 'two targets that both succeeded',
    targets: [settledPullRequest, completedTask],
    isMobile: false,
    defaultExpanded: false,
    expected: {
      text: `2 of 2 done·Resuming automatically${pullRequestLink}+1▸`,
      labelClass: null,
      linkClasses: [linkClass],
      waitClasses: [],
    },
  },
  {
    name: 'two settled targets opened on mobile',
    targets: [completedTask, closedPullRequest],
    isMobile: true,
    defaultExpanded: true,
    expected: {
      text: `2 of 2 done·Resuming automatically▾tq-34 Read the sample retry limitCompleted${pullRequestLink}Closed without merging`,
      labelClass: null,
      linkClasses: [`${linkClass} is-muted`, `${linkClass} is-muted`],
      waitClasses: [
        'waiting-targets-band-wait is-done',
        'waiting-targets-band-wait is-failed',
      ],
    },
  },
])(
  'marks the settled state of $name',
  ({ targets, isMobile, defaultExpanded, expected }) => {
    root = createRoot(container)
    act(() => {
      root?.render(
        <ConversationStatusBand
          state={{ kind: 'waiting', detail: null, targets }}
          elapsedSeconds={0}
          activeTool={undefined}
          backgroundTasks={[]}
          isMobile={isMobile}
          defaultExpanded={defaultExpanded}
        />,
      )
    })

    const classesOf = (selector: string) =>
      Array.from(container.querySelectorAll(selector), (element) =>
        element.getAttribute('class'),
      )
    const snapshot = () => ({
      text: container.textContent,
      labelClass: container
        .querySelector('.waiting-targets-band-head strong')
        ?.getAttribute('class'),
      linkClasses: classesOf('a'),
      waitClasses: classesOf('.waiting-targets-band-wait'),
    })
    expect(snapshot()).toEqual(expected)
  },
)

it.each([
  {
    name: 'pull request',
    kind: 'github_pull_request' as const,
    reference: 'https://github.com/example/service/pull/12',
    identifier: 'example/service#12',
    label: 'Waiting for merge',
  },
  {
    name: 'tq task',
    kind: 'tq_task' as const,
    reference: '34',
    identifier: 'tq-34',
    label: 'Waiting for completion',
  },
])(
  'names a $name that was never looked up only once',
  ({ kind, reference, identifier, label }) => {
    root = createRoot(container)
    act(() => {
      root?.render(
        <ConversationStatusBand
          state={{
            kind: 'waiting',
            detail: null,
            targets: [
              {
                id: 'fixture-target',
                kind,
                reference,
                title: identifier,
                url: null,
                state: 'waiting',
              },
            ],
          }}
          elapsedSeconds={0}
          activeTool={undefined}
          backgroundTasks={[]}
        />,
      )
    })

    expect(container.textContent).toBe(
      `${label}·Resumes automatically${identifier}`,
    )
  },
)

const runningWork = [
  ...backgroundTasks,
  {
    id: 'fixture-subagent',
    description: 'Survey the sample retry rules',
    elapsedSeconds: 150,
    kind: 'subagent' as const,
  },
]
const subagentOnly = runningWork.slice(2)
const command = 'Bash  cargo test'

// Local times, so that the band shows the same clock in any time zone.
function renderResting(
  props: Pick<
    Parameters<typeof ConversationStatusBand>[0],
    'backgroundTasks' | 'restartPending' | 'isMobile'
  >,
) {
  vi.useFakeTimers({ toFake: ['Date', 'setInterval', 'clearInterval'] })
  vi.setSystemTime(new Date(2030, 4, 2, 14, 14))
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationStatusBand
        state={{
          kind: 'resting',
          detail: null,
          rest: {
            since: new Date(2030, 4, 2, 14, 2).toISOString(),
            until: new Date(2030, 4, 2, 14, 32).toISOString(),
          },
        }}
        elapsedSeconds={92}
        activeTool={{ tool: 'sleep', target: '{"duration_ms":1800000}' }}
        {...props}
      />,
    )
  })
}

const pressStatusRow = () => {
  act(() => {
    container
      .querySelector<HTMLButtonElement>('.conversation-status-band-toggle')
      ?.click()
  })
}

it.each([
  { device: 'a desktop', isMobile: false },
  { device: 'a phone', isMobile: true },
])(
  'counts down a rest on $device and stops at zero past its end',
  ({ isMobile }) => {
    renderResting({ backgroundTasks: [], isMobile })
    const snapshot = () => ({
      line: firstLine(),
      hourglass:
        container.querySelector('.conversation-status-band-hourglass') !== null,
      monospace: container.querySelector('.is-monospace') !== null,
    })
    const band = (detail: string) => ({
      line: ['', 'Resting', '·', detail, '▸'],
      hourglass: true,
      monospace: false,
    })

    // At the start, half a minute before the end, and a minute after it.
    const snapshots = () =>
      [0, 17 * 60_000 + 30_000, 90_000].map((milliseconds) => {
        act(() => {
          vi.advanceTimersByTime(milliseconds)
        })
        return snapshot()
      })

    expect(snapshots()).toEqual(
      ['18m', '30s', '0s'].map((left) => band(`Resumes at 14:32 · in ${left}`)),
    )
  },
)

it('says when the rest began and that a message ends it once pressed', () => {
  renderResting({ backgroundTasks: [] })

  pressStatusRow()

  expect(
    Array.from(
      container.querySelectorAll('.conversation-status-band-expanded p'),
      (element) => element.textContent,
    ),
  ).toEqual([
    'Resting since 14:02. Resumes at 14:32, or as soon as you send a message.',
  ])
})

it('counts the running work of a rest while a restart is pending', () => {
  renderResting({ backgroundTasks: subagentOnly, restartPending: true })
  const line = firstLine()

  pressStatusRow()

  const snapshot = () => ({
    line,
    lead: container.querySelector('.conversation-status-band-running-lead')
      ?.textContent,
  })
  expect(snapshot()).toEqual({
    line: ['', 'Resting', '·', 'Subagents (1)', '▸'],
    lead: 'Resting since 14:02. Resumes at 14:32, or as soon as you send a message.',
  })
})

function renderRunningWork({
  kind,
  ...props
}: Pick<
  Parameters<typeof ConversationStatusBand>[0],
  'backgroundTasks' | 'restartPending' | 'isMobile'
> & { kind: 'working' | 'background-tasks' | 'compacting' }) {
  vi.useFakeTimers()
  vi.setSystemTime(new Date('2030-05-02T14:14:00.000Z'))
  root = createRoot(container)
  const startedAt = new Date(Date.now() - 92_000).toISOString()
  act(() => {
    root?.render(
      <ConversationStatusBand
        state={
          kind === 'compacting'
            ? { kind, detail: null, startedAt }
            : { kind, detail: null }
        }
        elapsedSeconds={92}
        activeTool={{ tool: 'exec', target: 'cargo test' }}
        {...props}
      />,
    )
  })
}

const firstLine = () =>
  Array.from(
    container.querySelectorAll('.conversation-status-band-row > :not(button)'),
    (element) => element.textContent,
  )

it.each([
  {
    name: 'background tasks and a subagent during a turn',
    props: {
      kind: 'working' as const,
      backgroundTasks: runningWork,
      restartPending: true,
    },
    expected: [
      '',
      'Working · 1m 32s',
      '·',
      'Background tasks (2)·Subagents (1)',
      '▸',
    ],
  },
  {
    name: 'a subagent during a turn on a phone',
    props: {
      kind: 'working' as const,
      backgroundTasks: subagentOnly,
      restartPending: true,
      isMobile: true,
    },
    expected: ['', 'Working', '·', 'Subagents (1)', '▸'],
  },
  {
    name: 'nothing else during a turn on a phone',
    props: {
      kind: 'working' as const,
      backgroundTasks: [],
      restartPending: true,
      isMobile: true,
    },
    expected: ['', 'Working · 1m 32s', '·', command, '▸'],
  },
  {
    name: 'background tasks and a subagent between turns',
    props: {
      kind: 'background-tasks' as const,
      backgroundTasks: runningWork,
      restartPending: true,
    },
    expected: ['', 'Background tasks (2)', '·', 'Subagents (1)', '▸'],
  },
  {
    name: 'only background tasks between turns',
    props: {
      kind: 'background-tasks' as const,
      backgroundTasks,
      restartPending: true,
    },
    expected: [
      '',
      'Background tasks (2)',
      '·',
      'Rebuild the sample index · 2m 8s',
      '▸',
    ],
  },
  {
    name: 'only a subagent between turns',
    props: {
      kind: 'background-tasks' as const,
      backgroundTasks: subagentOnly,
      restartPending: true,
    },
    expected: [
      '',
      'Subagents (1)',
      '·',
      'Survey the sample retry rules · 2m 30s',
      '▸',
    ],
  },
  {
    name: 'only a subagent between turns on a phone',
    props: {
      kind: 'background-tasks' as const,
      backgroundTasks: subagentOnly,
      restartPending: true,
      isMobile: true,
    },
    expected: [
      '',
      'Subagents (1)',
      '·',
      'Survey the sample retry rules · 2m 30s',
      '▸',
    ],
  },
  {
    name: 'only a subagent between turns without a pending restart',
    props: {
      kind: 'background-tasks' as const,
      backgroundTasks: subagentOnly,
      restartPending: false,
    },
    expected: [
      '',
      'Subagents (1)',
      '·',
      'Survey the sample retry rules · 2m 30s',
      '▸',
    ],
  },
  {
    name: 'only a subagent between turns on a phone without a pending restart',
    props: {
      kind: 'background-tasks' as const,
      backgroundTasks: subagentOnly,
      restartPending: false,
      isMobile: true,
    },
    expected: [
      '',
      'Subagents (1)',
      '·',
      'Survey the sample retry rules · 2m 30s',
      '▸',
    ],
  },
  {
    name: 'mixed work between turns without a pending restart',
    props: {
      kind: 'background-tasks' as const,
      backgroundTasks: runningWork,
      restartPending: false,
    },
    expected: ['', 'Background tasks (2)', '·', 'Subagents (1)', '▸'],
  },
  {
    name: 'mixed work between turns on a phone without a pending restart',
    props: {
      kind: 'background-tasks' as const,
      backgroundTasks: runningWork,
      restartPending: false,
      isMobile: true,
    },
    expected: ['', 'Background tasks (2)', '·', 'Subagents (1)', '▸'],
  },
  {
    name: 'running work without a pending restart',
    props: {
      kind: 'working' as const,
      backgroundTasks: runningWork,
      restartPending: false,
    },
    expected: ['', 'Working · 1m 32s', '·', command, '▸'],
  },
  {
    name: 'running work while the conversation is summarized',
    props: {
      kind: 'compacting' as const,
      backgroundTasks: runningWork,
      restartPending: true,
    },
    expected: ['', 'Compacting · 1m 32s', '', '▸'],
  },
])('writes the first line for $name', ({ props, expected }) => {
  renderRunningWork(props)

  expect(firstLine()).toEqual(expected)
})

it.each([
  {
    name: 'during a turn',
    kind: 'working' as const,
    expected: [
      command,
      'Background tasks (2)',
      'Rebuild the sample index·2m 8s',
      'Check the sample bundle·1m 2s',
      'Subagents (1)',
      'Survey the sample retry rules·2m 30s',
    ],
  },
  {
    name: 'between turns with a pending restart',
    kind: 'background-tasks' as const,
    expected: [
      'Background tasks (2)',
      'Rebuild the sample index·2m 8s',
      'Check the sample bundle·1m 2s',
      'Subagents (1)',
      'Survey the sample retry rules·2m 30s',
    ],
  },
  {
    name: 'between turns without a pending restart',
    kind: 'background-tasks' as const,
    restartPending: false,
    expected: [
      'Background tasks (2)',
      'Rebuild the sample index·2m 8s',
      'Check the sample bundle·1m 2s',
      'Subagents (1)',
      'Survey the sample retry rules·2m 30s',
    ],
  },
  {
    name: 'between turns on a phone without a pending restart',
    kind: 'background-tasks' as const,
    restartPending: false,
    isMobile: true,
    expected: [
      'Background tasks (2)',
      'Rebuild the sample index·2m 8s',
      'Check the sample bundle·1m 2s',
      'Subagents (1)',
      'Survey the sample retry rules·2m 30s',
    ],
  },
])('opens the counted work $name', async (testCase) => {
  const { kind, restartPending = true, isMobile = false, expected } = testCase
  renderRunningWork({
    kind,
    backgroundTasks: runningWork,
    restartPending,
    isMobile,
  })

  await userEvent.click(page.getByRole('button'))

  expect(
    Array.from(
      container.querySelectorAll(
        '[aria-label="Full status details"] :is(p, li)',
      ),
      (element) => element.textContent,
    ),
  ).toEqual(expected)
})

async function openLinkedTaskList() {
  renderRunningWork({
    kind: 'background-tasks',
    backgroundTasks: [
      {
        id: 'fixture-linked-task',
        description: 'https://example.com/a check',
        elapsedSeconds: 1,
        kind: 'background_task',
      },
      ...subagentOnly,
    ],
    restartPending: true,
  })

  await userEvent.click(page.getByRole('button'))
}

it('keeps the links of the counted work between turns', async () => {
  await openLinkedTaskList()

  expect(
    Array.from(
      container.querySelectorAll('[aria-label="Full status details"] a'),
      (link) => link.getAttribute('href'),
    ),
  ).toEqual(['https://example.com/a'])
})

function linkPlacementInTaskRow() {
  const row = container.querySelector('[aria-label="Full status details"] li')
  const name = row?.querySelector('span')
  const link = name?.querySelector('a')
  if (!row || !name || !link) return null
  const linkLeft = link.getBoundingClientRect().left
  return {
    roomForOutline: linkLeft - name.getBoundingClientRect().left,
    offsetInRow: linkLeft - row.getBoundingClientRect().left,
  }
}

it('leaves room for the focus outline of a link without moving its text', async () => {
  await openLinkedTaskList()

  expect(linkPlacementInTaskRow()).toEqual({
    roomForOutline: 4,
    offsetInRow: 0,
  })
})

it.each([
  {
    name: 'with counts',
    restartPending: true,
    expected: ['rgb(2, 2, 2)', 'rgb(2, 2, 2)'],
  },
  {
    name: 'without counts',
    restartPending: false,
    expected: ['rgb(1, 1, 1)'],
  },
])(
  'colors the dots of the first line $name',
  ({ restartPending, expected }) => {
    // The design tokens are not loaded here, so two distinct values stand in.
    container.style.setProperty('--aw-text-muted', 'rgb(1, 1, 1)')
    container.style.setProperty('--aw-text-disabled', 'rgb(2, 2, 2)')
    renderRunningWork({
      kind: 'working',
      backgroundTasks: runningWork,
      restartPending,
    })

    expect(
      Array.from(
        container.querySelectorAll(
          '.conversation-status-band-separator, .conversation-status-band-counts > [aria-hidden]',
        ),
        (dot) => getComputedStyle(dot).color,
      ),
    ).toEqual(expected)
  },
)

const reason = 'Waiting for the sample check'
const bothCounts = 'Background tasks (2) · Subagents (1)'
const backgroundList = [
  'Background tasks (2)',
  'Rebuild the sample index·2m 8s',
  'Check the sample bundle·1m 2s',
]
const subagentList = ['Subagents (1)', 'Survey the sample retry rules·2m 30s']

it.each([
  {
    name: 'a reason and nothing running',
    props: { detail: reason, backgroundTasks: [], isMobile: false },
    expected: {
      line: ['', 'Waiting', '·', reason, '▸'],
      below: [],
      opened: [reason],
    },
  },
  {
    name: 'a reason and only a subagent',
    props: { detail: reason, backgroundTasks: subagentOnly, isMobile: false },
    expected: {
      line: ['', 'Waiting', '·', reason, '·', 'Subagents (1)', '▸'],
      below: [],
      opened: [reason, ...subagentList],
    },
  },
  {
    name: 'a reason and both kinds on a desktop',
    props: { detail: reason, backgroundTasks: runningWork, isMobile: false },
    expected: {
      line: ['', 'Waiting', '·', reason, '·', bothCounts, '▸'],
      below: [],
      opened: [reason, ...backgroundList, ...subagentList],
    },
  },
  {
    name: 'a reason and only background tasks on a phone',
    props: { detail: reason, backgroundTasks, isMobile: true },
    expected: {
      line: ['', 'Waiting', '·', reason, '·', 'Background tasks (2)', '▸'],
      below: [],
      opened: [reason, ...backgroundList],
    },
  },
  {
    name: 'a reason and both kinds on a phone',
    props: { detail: reason, backgroundTasks: runningWork, isMobile: true },
    expected: {
      line: ['', 'Waiting', '·', reason, '▸'],
      below: [bothCounts],
      opened: [reason, ...backgroundList, ...subagentList],
    },
  },
  {
    name: 'no reason and only a subagent',
    props: { detail: null, backgroundTasks: subagentOnly, isMobile: false },
    expected: {
      line: ['', 'Waiting', '·', 'Subagents (1)', '▸'],
      below: [],
      opened: subagentList,
    },
  },
  {
    name: 'no reason and both kinds on a phone',
    props: { detail: null, backgroundTasks: runningWork, isMobile: true },
    expected: {
      line: ['', 'Waiting', '·', 'Background tasks (2)·Subagents (1)', '▸'],
      below: [],
      opened: [...backgroundList, ...subagentList],
    },
  },
])('counts what runs next to $name', async ({ props, expected }) => {
  const { detail, ...rest } = props
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationStatusBand
        state={{ kind: 'waiting', detail }}
        elapsedSeconds={0}
        activeTool={undefined}
        {...rest}
      />,
    )
  })
  const texts = (selector: string) =>
    Array.from(
      container.querySelectorAll(selector),
      (element) => element.textContent,
    )
  const line = firstLine()
  const below = texts('.conversation-status-band-counts-below')

  await userEvent.click(page.getByRole('button'))

  const snapshot = () => ({
    line,
    below,
    opened: texts('[aria-label="Full status details"] :is(p, li)'),
  })
  expect(snapshot()).toEqual(expected)
})

it('cuts a long reason rather than the counts', () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <ConversationStatusBand
        state={{ kind: 'waiting', detail: 'sample reason '.repeat(40) }}
        elapsedSeconds={0}
        activeTool={undefined}
        backgroundTasks={runningWork}
      />,
    )
  })

  const isCut = (selector: string) => {
    const element = container.querySelector(selector)
    return element === null ? null : element.scrollWidth > element.clientWidth
  }
  const snapshot = () => ({
    reason: isCut('.conversation-status-band-inline-detail'),
    counts: isCut('.conversation-status-band-reason-counts'),
  })
  expect(snapshot()).toEqual({ reason: true, counts: false })
})

it.each([
  { width: 1024, isMobile: false },
  { width: 390, isMobile: true },
])(
  'leaves a gap under a whole wait reason at $width px, not under a command',
  async ({ width, isMobile }) => {
    const { innerWidth, innerHeight } = window
    onTestFinished(() => page.viewport(innerWidth, innerHeight))
    await page.viewport(width, 844)
    root = createRoot(container)
    const gapUnderLead = (kind: 'waiting' | 'working') => {
      act(() => {
        root?.render(
          <ConversationStatusBand
            key={kind}
            state={{ kind, detail: reason }}
            elapsedSeconds={0}
            activeTool={{ tool: 'exec', target: 'cargo test' }}
            backgroundTasks={runningWork}
            restartPending
            isMobile={isMobile}
            defaultExpanded
          />,
        )
      })
      const lead = container.querySelector(
        '.conversation-status-band-running-lead',
      )
      return lead === null ? null : getComputedStyle(lead).paddingBottom
    }

    const snapshot = () => ({
      waiting: gapUnderLead('waiting'),
      working: gapUnderLead('working'),
    })
    expect(snapshot()).toEqual({ waiting: '10px', working: '0px' })
  },
)

const bothLabels = ['Background tasks (2)', 'Subagents (1)']

it.each(
  (['crit-review', 'draft-review', 'question', 'permission'] as const).flatMap(
    (kind) =>
      [
        { isMobile: false, width: 1024, linesForBoth: 1 },
        { isMobile: true, width: 390, linesForBoth: 2 },
      ].flatMap(({ linesForBoth, ...screen }) =>
        [
          {
            running: 'both kinds',
            tasks: runningWork,
            expected: { labels: bothLabels, lines: linesForBoth },
          },
          {
            running: 'a lone subagent',
            tasks: subagentOnly,
            expected: { labels: ['Subagents (1)'], lines: 1 },
          },
          {
            running: 'only background tasks',
            tasks: backgroundTasks,
            expected: { labels: ['Background tasks (2)'], lines: 1 },
          },
        ].map((work) => ({ kind, ...screen, ...work })),
      ),
  ),
)(
  'counts $running on the $kind button at $width px',
  async ({ kind, isMobile, width, tasks, expected }) => {
    const { innerWidth, innerHeight } = window
    onTestFinished(() => page.viewport(innerWidth, innerHeight))
    await page.viewport(width, 844)
    root = createRoot(container)
    act(() => {
      root?.render(
        <ConversationStatusBand
          state={{ kind, detail: 'sample detail' }}
          elapsedSeconds={0}
          activeTool={undefined}
          backgroundTasks={tasks}
          isMobile={isMobile}
        />,
      )
    })

    const summary = container.querySelector('summary')
    const labels = Array.from(
      summary?.querySelectorAll(
        '.conversation-status-band-counts > :not([aria-hidden])',
      ) ?? [],
    )
    const snapshot = () => ({
      labels: labels.map((label) => label.textContent),
      lines: new Set(
        labels.map((label) => Math.round(label.getBoundingClientRect().top)),
      ).size,
    })
    expect(snapshot()).toEqual(expected)
  },
)

const stoppedSession: Session = {
  id: 'fixture-session',
  category: 'needs_action',
  isPaused: false,
  kind: null,
  title: 'Refresh the sample service',
  preview: 'Sample preview',
  elapsedSeconds: 31,
  unread: false,
  task: null,
  repo: 'sample-org/sample-repo',
  project: 'sample service',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}

// The design tokens are not loaded here, so named stand-ins are set.
const tokenColors = {
  '--aw-color-warning': 'rgb(251, 191, 36)',
  '--aw-color-error': 'rgb(248, 113, 113)',
  '--aw-color-neutral': 'rgb(161, 161, 170)',
  '--aw-color-working': 'rgb(96, 165, 250)',
  '--aw-text-primary': 'rgb(250, 250, 250)',
  '--aw-border': 'rgb(42, 42, 42)',
}
const colorNames: Record<string, string> = {
  'rgb(251, 191, 36)': 'yellow',
  'rgb(248, 113, 113)': 'red',
  'rgb(161, 161, 170)': 'gray',
  'rgb(96, 165, 250)': 'blue',
  'rgb(250, 250, 250)': 'white',
  'rgb(42, 42, 42)': 'dim',
}

function renderedBand() {
  const band = container.querySelector('.conversation-status-band')
  if (band === null) return null
  const text = (selector: string) =>
    container.querySelector(selector)?.textContent ?? null
  const dot = container.querySelector('.conversation-status-band-dot')
  const icon = container.querySelector(
    '.conversation-status-band-hourglass, .conversation-status-band-check',
  )
  const label = container.querySelector('.conversation-status-band-label')
  const color = (value: string) => colorNames[value] ?? value
  const mark =
    dot !== null
      ? `${color(getComputedStyle(dot).backgroundColor)} ${getComputedStyle(dot).borderRadius === '0px' ? 'square' : 'dot'}`
      : icon === null
        ? null
        : `${color(getComputedStyle(icon).color)} ${icon.classList.contains('conversation-status-band-check') ? 'check' : 'hourglass'}`
  return {
    mark,
    label: label?.textContent,
    labelColor: label === null ? null : color(getComputedStyle(label).color),
    detail: text('.conversation-status-band-inline-detail'),
    counts: text(
      '.conversation-status-band-counts, .conversation-status-band-reason-counts, .conversation-status-band-counts-below',
    ),
    line: color(getComputedStyle(band).borderTopColor),
  }
}

const stoppedBand = (label: string, mark: string, labelColor: string) => ({
  mark,
  label,
  labelColor,
  detail: 'Sample preview',
  counts: null,
  line: 'dim',
})
const cardBand = (label: string) => ({
  mark: 'yellow square',
  label,
  labelColor: 'yellow',
  detail: 'Sample preview',
  counts: null,
  line: 'yellow',
})
const compactingBand = (mark: string) => ({
  mark,
  label: 'Compacting · 0s',
  labelColor: 'white',
  detail: '',
  counts: null,
  line: 'dim',
})

it.each([
  ...(
    [
      ['Proposal', stoppedBand('Proposal', 'yellow square', 'yellow')],
      ['Todo', stoppedBand('To-do', 'yellow square', 'yellow')],
      ['Stopped', stoppedBand('Stopped', 'yellow square', 'yellow')],
      [null, stoppedBand('Stopped', 'yellow square', 'yellow')],
      ['Error', stoppedBand('Error', 'red square', 'red')],
      ['Review', stoppedBand('Review', 'yellow square', 'yellow')],
      ['Question', cardBand('Question')],
      ['Approve', cardBand('Permission')],
      ['Plan', cardBand('Plan')],
    ] as const
  ).map(([kind, expected]) => ({
    category: 'needs_action' as const,
    kind,
    running: false,
    expected,
  })),
  ...(
    [
      ['Plan', cardBand('Plan')],
      ['Review', stoppedBand('Review', 'yellow square', 'yellow')],
    ] as const
  ).map(([kind, expected]) => ({
    category: 'needs_action' as const,
    kind,
    running: true,
    expected: { ...expected, counts: 'Background tasks (2)' },
  })),
  {
    category: 'later' as const,
    kind: null,
    running: true,
    expected: {
      ...stoppedBand('Later', 'gray square', 'white'),
      counts: 'Background tasks (2)',
    },
  },
  {
    category: 'later' as const,
    kind: 'Error',
    running: true,
    expected: {
      ...stoppedBand('Later', 'red square', 'white'),
      counts: 'Background tasks (2)',
    },
  },
  {
    category: 'later' as const,
    kind: null,
    running: false,
    expected: null,
  },
  {
    category: 'waiting' as const,
    kind: null,
    running: false,
    expected: stoppedBand('Waiting', 'gray hourglass', 'white'),
  },
  {
    category: 'done' as const,
    kind: null,
    running: false,
    expected: null,
  },
  ...(
    [
      ['waiting', null, 'gray hourglass'],
      ['needs_action', 'Question', 'yellow square'],
      ['needs_action', 'Error', 'red square'],
      ['later', null, 'gray square'],
      ['later', 'Error', 'red square'],
      ['done', null, 'gray check'],
      ['in_progress', null, 'blue dot'],
    ] as const
  ).map(([category, kind, mark]) => ({
    category,
    kind,
    compactingStartedAt: '2099-01-01T00:00:00.000Z',
    running: true,
    expected: compactingBand(mark),
  })),
])(
  'marks a $category session of kind $kind with running work $running',
  ({
    category,
    kind,
    compactingStartedAt,
    running,
    expected,
  }: {
    category: Session['category']
    kind: Session['kind']
    compactingStartedAt?: string | undefined
    running: boolean
    expected: ReturnType<typeof renderedBand> | null
  }) => {
    for (const [name, value] of Object.entries(tokenColors)) {
      container.style.setProperty(name, value)
    }
    container.style.color = tokenColors['--aw-text-primary']
    const state = getConversationStatusBandState({
      session: {
        ...stoppedSession,
        category,
        kind,
        ...(compactingStartedAt === undefined ? {} : { compactingStartedAt }),
        activityStatus: category === 'waiting' ? 'waiting' : 'stopped',
      },
      messages: [],
      backgroundTasks: running ? backgroundTasks : [],
    })
    root = createRoot(container)
    act(() => {
      root?.render(
        <ConversationStatusBand
          state={state}
          elapsedSeconds={0}
          activeTool={undefined}
          backgroundTasks={running ? backgroundTasks : []}
        />,
      )
    })

    expect(renderedBand()).toEqual(expected)
  },
)

it.each([
  { width: 760, isMobile: false },
  { width: 390, isMobile: true },
])(
  'aligns what runs under a square band with its label at $width px',
  async ({ width, isMobile }) => {
    const { innerWidth, innerHeight } = window
    onTestFinished(() => page.viewport(innerWidth, innerHeight))
    await page.viewport(width, 844)
    container.style.width = `${String(width)}px`
    root = createRoot(container)
    act(() => {
      root?.render(
        <ConversationStatusBand
          state={{ kind: 'later', detail: 'Waiting for the sample check' }}
          elapsedSeconds={0}
          activeTool={undefined}
          backgroundTasks={runningWork}
          isMobile={isMobile}
          defaultExpanded
        />,
      )
    })

    const textLeft = (selector: string) => {
      const element = container.querySelector(selector)
      if (element === null) return null
      return Math.round(
        element.getBoundingClientRect().left +
          Number.parseFloat(getComputedStyle(element).paddingLeft),
      )
    }
    const labelLeft = textLeft('.conversation-status-band-label')
    const snapshot = () => ({
      list: textLeft('.conversation-status-band-running-work'),
      countsBelow: textLeft('.conversation-status-band-counts-below'),
    })
    expect(snapshot()).toEqual({
      list: labelLeft,
      countsBelow: isMobile ? labelLeft : null,
    })
  },
)
