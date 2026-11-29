import { act, type ComponentProps, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { type WaitCandidate, WaitPalette } from '#components/wait-palette'

const task: WaitCandidate = {
  id: 'task-imaginary-plan',
  kind: 'task',
  number: 713,
  title: 'Outline a fictional feature',
  priority: 1,
  parentTaskNumber: 701,
}
const pullRequest: WaitCandidate = {
  id: 'pull-request-imaginary-release',
  kind: 'pull-request',
  number: 821,
  title: 'Publish an imaginary update',
  repository: 'paper-boat',
  ciState: 'InProgress',
}
const issue: WaitCandidate = {
  id: 'issue-imaginary-navigation',
  kind: 'issue',
  number: 934,
  title: 'Track a fictional concern',
  repository: 'paper-boat',
}
const session: WaitCandidate = {
  id: 'session-imaginary-review',
  kind: 'session',
  title: 'Review an imaginary plan',
  waitsForTask: 'waits for tq #713',
  sessionDetails: {
    title: 'Review an imaginary plan',
    category: 'in_progress',
    kind: null,
    elapsedSeconds: 1800,
    preview: null,
    task: {
      id: 'task-imaginary-plan',
      number: 713,
      title: 'Outline a fictional feature',
      priority: 1,
    },
    repo: 'paper-boat',
    branch: null,
    engine: 'claude',
    workType: 'development',
  },
}

let container: HTMLDivElement
let root: Root | null = null
let previousScrollIntoView: PropertyDescriptor | undefined
let scrollMethodStubbed = false

function renderPalette(
  props: Partial<ComponentProps<typeof WaitPalette>> = {},
) {
  root = createRoot(container)
  act(() => {
    root?.render(
      <WaitPalette
        sessionTitle="Prepare an imaginary announcement"
        sessionCategory="in_progress"
        sessionTask={task}
        linkedSessionCount={2}
        candidates={[pullRequest, issue]}
        relatedCandidates={[task, session]}
        recentCandidates={[]}
        {...props}
      />,
    )
  })
}

function InteractivePalette({
  onToggleCandidate,
}: {
  onToggleCandidate: (candidate: WaitCandidate) => void
}) {
  const [activeCandidateId, setActiveCandidateId] = useState<string | null>(
    null,
  )
  return (
    <WaitPalette
      activeCandidateId={activeCandidateId}
      candidates={[pullRequest, issue]}
      onActiveCandidateChange={setActiveCandidateId}
      onToggleCandidate={onToggleCandidate}
      recentCandidates={[]}
      relatedCandidates={[task, session]}
      sessionTask={task}
      sessionTitle="Prepare an imaginary announcement"
    />
  )
}

function pressKey(target: HTMLElement, key: string, isComposing = false) {
  const event = new KeyboardEvent('keydown', {
    key,
    bubbles: true,
    cancelable: true,
    isComposing,
  })
  target.dispatchEvent(event)
  return event
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.unstubAllGlobals()
  if (scrollMethodStubbed) {
    if (previousScrollIntoView === undefined) {
      Reflect.deleteProperty(HTMLElement.prototype, 'scrollIntoView')
    } else {
      Object.defineProperty(
        HTMLElement.prototype,
        'scrollIntoView',
        previousScrollIntoView,
      )
    }
  }
  previousScrollIntoView = undefined
  scrollMethodStubbed = false
})

it('shows related and recent groups while the search field is empty', () => {
  renderPalette({ recentCandidates: [pullRequest] })

  const snapshot = () => ({
    groups: Array.from(
      container.querySelectorAll('.wait-palette-group'),
      (group) => group.getAttribute('aria-label'),
    ),
    matchingHeading:
      container.querySelector('.wait-palette-group[aria-label="MATCHING"]') !==
      null,
  })
  expect(snapshot()).toEqual({
    groups: ['RELATED TO THIS SESSION', 'RECENT'],
    matchingHeading: false,
  })
})

it('groups search results by candidate type', () => {
  renderPalette({
    query: 'imaginary',
    candidates: [task, pullRequest, issue, session],
    relatedCandidates: [],
  })

  expect(
    Array.from(container.querySelectorAll('.wait-palette-group'), (group) => ({
      title: group.getAttribute('aria-label'),
      candidateTitles: Array.from(
        group.querySelectorAll('[data-wait-candidate-title]'),
        (title) => title.textContent,
      ),
    })),
  ).toEqual([
    { title: 'TQ TASKS', candidateTitles: ['Outline a fictional feature'] },
    {
      title: 'ISSUES AND PRS',
      candidateTitles: [
        'Publish an imaginary update',
        'Track a fictional concern',
      ],
    },
    { title: 'SESSIONS', candidateTitles: ['Review an imaginary plan'] },
  ])
})

it('shows Wait and the empty state when nothing is selected', () => {
  renderPalette({ candidates: [], relatedCandidates: [], recentCandidates: [] })

  const button =
    container.querySelector<HTMLButtonElement>('.wait-palette-wait')
  const snapshot = () => ({
    label: button?.textContent,
    disabled: button?.disabled,
    status: Array.from(
      container.querySelectorAll('[role="status"]'),
      (status) => status.textContent,
    ),
    summary:
      container.querySelector('.wait-palette-summary')?.textContent ?? null,
  })
  expect(snapshot()).toEqual({
    label: 'Wait',
    disabled: true,
    status: ['No candidates found.'],
    summary: null,
  })
})

it('shows the selected conditions and the number of linked sessions', () => {
  renderPalette({ selectedCandidates: [pullRequest, task] })

  const snapshot = () => ({
    summary: Array.from(
      container.querySelectorAll('.wait-palette-summary p'),
      (line) => line.textContent,
    ),
    label: container.querySelector('.wait-palette-wait')?.textContent,
    disabled:
      container.querySelector<HTMLButtonElement>('.wait-palette-wait')
        ?.disabled,
  })
  expect(snapshot()).toEqual({
    summary: [
      'Waits until PR #821 is merged and tq #713 is closed',
      'Saved on tq #713, so both of its sessions go to Later.',
    ],
    label: 'Wait for 2⌘ ↵',
    disabled: false,
  })
})

it('moves with arrow keys and toggles the active candidate with Space', () => {
  const onToggleCandidate = vi.fn<(candidate: WaitCandidate) => void>()
  root = createRoot(container)
  act(() => {
    root?.render(<InteractivePalette onToggleCandidate={onToggleCandidate} />)
  })
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Search sessions, tasks, issues, and pull requests"]',
  )
  if (input === null) throw new Error('WaitPalette search was not rendered')

  let downEvent: KeyboardEvent | undefined
  let spaceEvent: KeyboardEvent | undefined
  let enterEvent: KeyboardEvent | undefined
  act(() => {
    downEvent = pressKey(input, 'ArrowDown')
  })
  const activeRow = container.querySelector<HTMLButtonElement>(
    '.wait-palette-row[data-active="true"]',
  )
  if (activeRow === null)
    throw new Error('Active candidate row was not rendered')
  act(() => {
    spaceEvent = pressKey(activeRow, ' ')
  })
  act(() => {
    enterEvent = pressKey(activeRow, 'Enter')
  })

  const snapshot = () => ({
    activeCandidateTitles: Array.from(
      container.querySelectorAll('.wait-palette-row[data-active="true"]'),
      (row) => row.querySelector('[data-wait-candidate-title]')?.textContent,
    ),
    toggledCandidates: onToggleCandidate.mock.calls.map(([candidate]) => ({
      id: candidate.id,
      title: candidate.title,
    })),
    keyboardHints: Array.from(
      container.querySelectorAll('.wait-palette-hints span'),
      (hint) => hint.textContent.replaceAll(/\s+/g, ' ').trim(),
    ),
    filterHint: container.querySelector('.wait-palette-filter-hint')
      ?.textContent,
    defaultPrevented: [
      downEvent?.defaultPrevented,
      spaceEvent?.defaultPrevented,
      enterEvent?.defaultPrevented,
    ],
  })
  expect(snapshot()).toEqual({
    activeCandidateTitles: ['Outline a fictional feature'],
    toggledCandidates: [
      { id: 'task-imaginary-plan', title: 'Outline a fictional feature' },
    ],
    keyboardHints: ['Space Add'],
    filterHint: '# tq task',
    defaultPrevented: [true, true, true],
  })
})

it('keeps spaces available for search while a candidate is active', () => {
  const onToggleCandidate = vi.fn<(candidate: WaitCandidate) => void>()
  renderPalette({ activeCandidateId: task.id, onToggleCandidate })
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Search sessions, tasks, issues, and pull requests"]',
  )
  if (input === null) throw new Error('WaitPalette search was not rendered')
  input.focus()

  let spaceEvent: KeyboardEvent | undefined
  act(() => {
    spaceEvent = pressKey(input, ' ')
  })

  const snapshot = () => ({
    defaultPrevented: spaceEvent?.defaultPrevented,
    toggledCandidates: onToggleCandidate.mock.calls,
  })
  expect(snapshot()).toEqual({
    defaultPrevented: false,
    toggledCandidates: [],
  })
})

it('ignores navigation and selection keys while an IME composition is active', () => {
  const onActiveCandidateChange = vi.fn<(id: string) => void>()
  const onToggleCandidate = vi.fn<(candidate: WaitCandidate) => void>()
  renderPalette({
    activeCandidateId: task.id,
    onActiveCandidateChange,
    onToggleCandidate,
  })
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Search sessions, tasks, issues, and pull requests"]',
  )
  if (input === null) throw new Error('WaitPalette search was not rendered')

  let arrowEvent: KeyboardEvent | undefined
  let spaceEvent: KeyboardEvent | undefined
  let enterEvent: KeyboardEvent | undefined
  act(() => {
    arrowEvent = pressKey(input, 'ArrowDown', true)
    spaceEvent = pressKey(input, ' ', true)
    enterEvent = pressKey(input, 'Enter', true)
  })

  const snapshot = () => ({
    activeCandidateId:
      container
        .querySelector('.wait-palette-row[data-active="true"]')
        ?.getAttribute('data-candidate-id') ?? null,
    activeChanges: onActiveCandidateChange.mock.calls,
    toggledCandidates: onToggleCandidate.mock.calls,
    defaultPrevented: [
      arrowEvent?.defaultPrevented,
      spaceEvent?.defaultPrevented,
      enterEvent?.defaultPrevented,
    ],
  })
  expect(snapshot()).toEqual({
    activeCandidateId: task.id,
    activeChanges: [],
    toggledCandidates: [],
    defaultPrevented: [false, false, false],
  })
})

it('scrolls the active candidate row into view', () => {
  previousScrollIntoView = Object.getOwnPropertyDescriptor(
    HTMLElement.prototype,
    'scrollIntoView',
  )
  scrollMethodStubbed = true
  const scrollIntoView = vi.fn()
  Object.defineProperty(HTMLElement.prototype, 'scrollIntoView', {
    configurable: true,
    value: scrollIntoView,
  })
  renderPalette({ activeCandidateId: task.id })

  expect(scrollIntoView.mock.calls).toEqual([[{ block: 'nearest' }]])
})

it('keeps load and submission errors with the same copy distinct', () => {
  renderPalette({
    errors: [
      { type: 'load', message: 'Could not complete the action.' },
      { type: 'submission', message: 'Could not complete the action.' },
    ],
  })

  expect(
    Array.from(container.querySelectorAll('[role="alert"]'), (alert) => ({
      type: alert.getAttribute('data-error-type'),
      text: alert.textContent,
    })),
  ).toEqual([
    { type: 'load', text: 'Could not complete the action.' },
    { type: 'submission', text: 'Could not complete the action.' },
  ])
})

it.each([false, true])(
  'shows the no-task message without search or footer on mobile=%s',
  async (isMobile) => {
    const onCancel = vi.fn<() => void>()
    renderPalette({
      isMobile,
      onCancel,
      sessionTask: null,
      candidates: [],
      relatedCandidates: [],
      recentCandidates: [],
    })
    const dialog = container.querySelector<HTMLElement>('[role="dialog"]')
    const cancel = container.querySelector<HTMLButtonElement>(
      '.wait-palette-cancel',
    )

    if (isMobile) {
      if (cancel === null) throw new Error('Mobile Cancel was not rendered')
      await userEvent.click(cancel)
    } else if (dialog !== null) {
      dialog.focus()
      await userEvent.keyboard('{Escape}')
    }

    const snapshot = () => ({
      searchCount: container.querySelectorAll('.wait-palette-search').length,
      footerCount: container.querySelectorAll('.wait-palette-footer').length,
      desktopEscapeHintCount: container.querySelectorAll('.wait-palette-escape')
        .length,
      chips: Array.from(
        container.querySelectorAll(
          '.wait-palette-entry-chip, .wait-palette-session-chip',
        ),
        (chip) => chip.textContent,
      ),
      heading: container.querySelector('.wait-palette-no-task h2')?.textContent,
      description: container.querySelector('.wait-palette-no-task p')
        ?.textContent,
      cancelCount: container.querySelectorAll('.wait-palette-cancel').length,
      cancelCalls: onCancel.mock.calls,
    })
    expect(snapshot()).toEqual({
      searchCount: 0,
      footerCount: 0,
      desktopEscapeHintCount: 0,
      chips: ['› Later until done…', 'Prepare an imaginary announcement'],
      heading: 'This session has no tq task',
      description:
        'What it waits for is saved on its tq task, so every session of that task waits with it. Link a tq task to this session first.',
      cancelCount: isMobile ? 1 : 0,
      cancelCalls: [[]],
    })
  },
)
