import { act, type ComponentProps, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, onTestFinished, vi } from 'vitest'
import { page, userEvent } from 'vitest/browser'

import { WaitPalette } from '#components/wait-palette'
import type { WaitCandidate } from '#components/wait-palette-types'

const task: WaitCandidate = {
  id: 'task-imaginary-plan',
  reference: 'task-imaginary-plan',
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
  reference: 'task-imaginary-plan',
  kind: 'session',
  title: 'Review an imaginary plan',
  waitsForTask: 'waits for tq-713',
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
  query = '',
  isMobile = false,
}: {
  onToggleCandidate: (candidate: WaitCandidate) => void
  query?: string
  isMobile?: boolean
}) {
  const [activeCandidateId, setActiveCandidateId] = useState<string | null>(
    null,
  )
  return (
    <WaitPalette
      isMobile={isMobile}
      activeCandidateId={activeCandidateId}
      candidates={
        query.length === 0
          ? [pullRequest, issue]
          : [task, pullRequest, issue, session]
      }
      onActiveCandidateChange={setActiveCandidateId}
      onToggleCandidate={onToggleCandidate}
      linkedSessionCount={2}
      query={query}
      recentCandidates={[]}
      relatedCandidates={[task, session]}
      sessionTask={task}
      sessionTitle="Prepare an imaginary announcement"
    />
  )
}

function TaskPrefixPalette({ initialQuery }: { initialQuery: string }) {
  const [query, setQuery] = useState(initialQuery)
  return (
    <WaitPalette
      sessionTitle="Prepare an imaginary announcement"
      sessionTask={task}
      linkedSessionCount={2}
      candidates={[task, pullRequest, issue, session]}
      query={query}
      onQueryChange={setQuery}
      relatedCandidates={[]}
      recentCandidates={[]}
    />
  )
}

function SelectablePalette() {
  const [selectedCandidates, setSelectedCandidates] = useState<WaitCandidate[]>(
    [],
  )
  const toggleCandidate = (candidate: WaitCandidate) => {
    setSelectedCandidates((current) =>
      current.some(({ id }) => id === candidate.id)
        ? current.filter(({ id }) => id !== candidate.id)
        : [...current, candidate],
    )
  }
  return (
    <WaitPalette
      sessionTitle="Prepare an imaginary announcement"
      sessionTask={task}
      linkedSessionCount={2}
      candidates={[pullRequest, issue]}
      onToggleCandidate={toggleCandidate}
      relatedCandidates={[task, session]}
      recentCandidates={[]}
      selectedCandidates={selectedCandidates}
    />
  )
}

function pressKey(
  target: HTMLElement,
  key: string,
  init: KeyboardEventInit = {},
) {
  const event = new KeyboardEvent('keydown', {
    key,
    bubbles: true,
    cancelable: true,
    ...init,
  })
  target.dispatchEvent(event)
  return event
}

function candidateName(row: Element) {
  return row.getAttribute('aria-label')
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
      candidateNames: Array.from(
        group.querySelectorAll('[role="option"]'),
        candidateName,
      ),
    })),
  ).toEqual([
    {
      title: 'TQ TASKS',
      candidateNames: ['tq-713 Outline a fictional feature'],
    },
    {
      title: 'ISSUES AND PRS',
      candidateNames: [
        'PR #821 Publish an imaginary update',
        'issue #934 Track a fictional concern',
      ],
    },
    { title: 'SESSIONS', candidateNames: ['Review an imaginary plan'] },
  ])
})

it('marks candidate lists as multiselectable', () => {
  renderPalette({
    query: 'imaginary',
    candidates: [task, pullRequest, issue, session],
    relatedCandidates: [],
  })

  expect(
    Array.from(container.querySelectorAll('[role="listbox"]'), (listbox) =>
      listbox.getAttribute('aria-multiselectable'),
    ),
  ).toEqual(['true', 'true', 'true'])
})

it('announces selected and unselected candidate options after a selection', async () => {
  root = createRoot(container)
  act(() => {
    root?.render(<SelectablePalette />)
  })
  const taskRow = container.querySelector<HTMLElement>(
    `[role="option"][data-candidate-id="${task.id}"]`,
  )
  if (taskRow === null)
    throw new Error('Related task candidate was not rendered')

  await userEvent.click(taskRow)

  expect(
    Array.from(container.querySelectorAll('[role="option"]'), (row) => ({
      name: candidateName(row),
      selected: row.getAttribute('aria-selected'),
    })),
  ).toEqual([
    { name: 'tq-713 Outline a fictional feature', selected: 'true' },
    { name: 'Review an imaginary plan', selected: 'false' },
  ])
})

it('renders a recent session without details through the Inbox row component', () => {
  const recentSession: WaitCandidate = {
    id: 'session-imaginary-setup',
    kind: 'session',
    title: 'Review an imagined setup',
    detail: 'paper-boat',
  }
  renderPalette({ relatedCandidates: [], recentCandidates: [recentSession] })
  const row = container.querySelector<HTMLElement>(
    `[role="option"][data-candidate-id="${recentSession.id}"]`,
  )
  if (row === null) throw new Error('Recent session candidate was not rendered')

  const snapshot = () => ({
    renderedWithSessionRow:
      row.querySelector('[data-session-row-content]') !== null,
    title: row.querySelector('.session-title')?.textContent ?? null,
    repository: row.querySelector('.session-repo-line')?.textContent ?? null,
    status: row.querySelector('.session-row-status')?.textContent ?? null,
    task: row.querySelector('.session-task')?.textContent ?? null,
    age: row.querySelector('.session-age')?.textContent ?? null,
  })
  expect(snapshot()).toEqual({
    renderedWithSessionRow: true,
    title: 'Review an imagined setup',
    repository: 'paper-boat',
    status: null,
    task: null,
    age: null,
  })
})

it.each([
  {
    label: 'Sessions',
    groupName: 'SESSIONS',
    candidateNames: ['Review an imaginary plan'],
  },
  {
    label: 'tq tasks #',
    groupName: 'TQ TASKS',
    candidateNames: ['tq-713 Outline a fictional feature'],
  },
  {
    label: 'Issues and PRs',
    groupName: 'ISSUES AND PRS',
    candidateNames: [
      'PR #821 Publish an imaginary update',
      'issue #934 Track a fictional concern',
    ],
  },
])(
  'filters search results with the $label scope tab',
  ({ label, groupName, candidateNames }) => {
    renderPalette({
      query: 'imaginary',
      candidates: [task, pullRequest, issue, session],
      relatedCandidates: [],
    })
    const selectedTab = Array.from(
      container.querySelectorAll<HTMLButtonElement>('.wait-palette-tab'),
    ).find((tab) => tab.textContent === label)
    if (selectedTab === undefined)
      throw new Error(`${label} tab was not rendered`)

    act(() => {
      selectedTab.click()
    })

    const snapshot = () => ({
      tabNames: Array.from(
        container.querySelectorAll('.wait-palette-tab'),
        (tab) => tab.textContent,
      ),
      selectedTab: selectedTab.getAttribute('aria-pressed'),
      groupNames: Array.from(
        container.querySelectorAll('.wait-palette-group'),
        (group) => group.getAttribute('aria-label'),
      ),
      candidateNames: Array.from(
        container.querySelectorAll('[role="option"]'),
        candidateName,
      ),
    })
    expect(snapshot()).toEqual({
      tabNames: ['All', 'Sessions', 'tq tasks #', 'Issues and PRs'],
      selectedTab: 'true',
      groupNames: [groupName],
      candidateNames,
    })
  },
)

it.each(['#imaginary', '＃imaginary'])(
  'removes the task prefix of %s when a different scope tab is selected',
  async (initialQuery) => {
    root = createRoot(container)
    act(() => {
      root?.render(<TaskPrefixPalette initialQuery={initialQuery} />)
    })
    const input = container.querySelector<HTMLInputElement>(
      '[aria-label="Search sessions, tasks, issues, and pull requests"]',
    )
    const sessionsTab = Array.from(
      container.querySelectorAll<HTMLButtonElement>('.wait-palette-tab'),
    ).find((tab) => tab.textContent === 'Sessions')
    if (input === null) throw new Error('WaitPalette search was not rendered')
    if (sessionsTab === undefined)
      throw new Error('Sessions tab was not rendered')

    await userEvent.click(sessionsTab)

    const snapshot = () => ({
      query: input.value,
      selectedTab: sessionsTab.getAttribute('aria-pressed'),
      groups: Array.from(
        container.querySelectorAll('.wait-palette-group'),
        (group) => group.getAttribute('aria-label'),
      ),
      candidates: Array.from(
        container.querySelectorAll('[role="option"]'),
        candidateName,
      ),
    })
    expect(snapshot()).toEqual({
      query: 'imaginary',
      selectedTab: 'true',
      groups: ['SESSIONS'],
      candidates: ['Review an imaginary plan'],
    })
  },
)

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
    label: 'Wait⌘↵',
    disabled: true,
    status: ['No candidates found.'],
    summary: null,
  })
})

it('shows the selected conditions and the tq task receiving the blockers', () => {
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
      'Waits until PR #821 is merged and tq-713 is closed',
      'Saved on tq-713, so both of its sessions go to Later.',
    ],
    label: 'Wait for 2⌘↵',
    disabled: false,
  })
})

it.each([
  {
    linkedSessionCount: 1,
    expectedLine: 'Saved on tq-713, so its session goes to Later.',
  },
  {
    linkedSessionCount: 3,
    expectedLine: 'Saved on tq-713, so all 3 of its sessions go to Later.',
  },
])(
  'describes $linkedSessionCount linked sessions in the Later summary',
  ({ linkedSessionCount, expectedLine }) => {
    renderPalette({ linkedSessionCount, selectedCandidates: [task] })

    const summary = Array.from(
      container.querySelectorAll('.wait-palette-summary p'),
      (line) => line.textContent,
    )
    expect(summary).toEqual(['Waits until tq-713 is closed', expectedLine])
  },
)

it('describes a selected session by its linked task', () => {
  renderPalette({ selectedCandidates: [session] })

  const snapshot = () =>
    Array.from(
      container.querySelectorAll('.wait-palette-summary p'),
      (line) => line.textContent,
    )
  expect(snapshot()).toEqual([
    'Waits until tq-713 is closed',
    'Saved on tq-713, so both of its sessions go to Later.',
  ])
})

it('explains task-wide Later when the task has no number', () => {
  renderPalette({
    sessionTask: {
      id: 'task-imaginary-plan',
      kind: 'task',
      title: 'Outline a fictional feature',
    },
    selectedCandidates: [pullRequest],
  })

  expect(
    Array.from(
      container.querySelectorAll('.wait-palette-summary p'),
      (line) => line.textContent,
    ),
  ).toEqual([
    'Waits until PR #821 is merged',
    'Saved on its tq task, so both of its sessions go to Later.',
  ])
})

it('summarizes the same blocker reference only once', () => {
  renderPalette({ selectedCandidates: [session, task] })

  const snapshot = () => ({
    summary: Array.from(
      container.querySelectorAll('.wait-palette-summary p'),
      (line) => line.textContent,
    ),
    waitLabel: container.querySelector('.wait-palette-wait')?.textContent,
  })
  expect(snapshot()).toEqual({
    summary: [
      'Waits until tq-713 is closed',
      'Saved on tq-713, so both of its sessions go to Later.',
    ],
    waitLabel: 'Wait for 2⌘↵',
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
  const activeRow = container.querySelector<HTMLElement>(
    '.wait-palette-row[data-active="true"]',
  )
  if (activeRow === null)
    throw new Error('Active candidate row was not rendered')
  act(() => {
    spaceEvent = pressKey(input, ' ')
  })
  act(() => {
    enterEvent = pressKey(input, 'Enter')
  })

  const snapshot = () => ({
    activeCandidateNames: Array.from(
      container.querySelectorAll('.wait-palette-row[data-active="true"]'),
      candidateName,
    ),
    inputRemainsFocused: document.activeElement === input,
    inputActiveDescendant: input.getAttribute('aria-activedescendant'),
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
    activeCandidateNames: ['Review an imaginary plan'],
    inputRemainsFocused: true,
    inputActiveDescendant: activeRow.id,
    toggledCandidates: [
      { id: 'session-imaginary-review', title: 'Review an imaginary plan' },
    ],
    keyboardHints: ['Space Add', '⌫ Remove', 'Tab Scope'],
    filterHint: '# tq task',
    defaultPrevented: [true, true, false],
  })
})

it('adds a search result with Space after keyboard navigation', () => {
  const onToggleCandidate = vi.fn<(candidate: WaitCandidate) => void>()
  root = createRoot(container)
  act(() => {
    root?.render(
      <InteractivePalette
        onToggleCandidate={onToggleCandidate}
        query="imaginary"
      />,
    )
  })
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Search sessions, tasks, issues, and pull requests"]',
  )
  if (input === null) throw new Error('WaitPalette search was not rendered')

  let arrowEvent: KeyboardEvent | undefined
  let spaceEvent: KeyboardEvent | undefined
  act(() => {
    arrowEvent = pressKey(input, 'ArrowDown')
  })
  act(() => {
    spaceEvent = pressKey(input, ' ')
  })

  const snapshot = () => ({
    activeName: container
      .querySelector('.wait-palette-row[data-active="true"]')
      ?.getAttribute('aria-label'),
    inputRemainsFocused: document.activeElement === input,
    toggledCandidates: onToggleCandidate.mock.calls.map(([candidate]) => ({
      id: candidate.id,
      title: candidate.title,
    })),
    defaultPrevented: [
      arrowEvent?.defaultPrevented,
      spaceEvent?.defaultPrevented,
    ],
  })
  expect(snapshot()).toEqual({
    activeName: 'tq-713 Outline a fictional feature',
    inputRemainsFocused: true,
    toggledCandidates: [
      { id: 'task-imaginary-plan', title: 'Outline a fictional feature' },
    ],
    defaultPrevented: [true, true],
  })
})

it('moves Space activation to a candidate selected with the pointer', () => {
  const onToggleCandidate = vi.fn<(candidate: WaitCandidate) => void>()
  root = createRoot(container)
  act(() => {
    root?.render(
      <InteractivePalette
        onToggleCandidate={onToggleCandidate}
        query="imaginary"
      />,
    )
  })
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Search sessions, tasks, issues, and pull requests"]',
  )
  const pullRequestRow = container.querySelector<HTMLElement>(
    `[role="option"][data-candidate-id="${pullRequest.id}"]`,
  )
  if (input === null) throw new Error('WaitPalette search was not rendered')
  if (pullRequestRow === null)
    throw new Error('Pull request candidate was not rendered')

  act(() => {
    pressKey(input, 'ArrowDown')
  })
  act(() => {
    pullRequestRow.click()
  })
  let spaceEvent: KeyboardEvent | undefined
  act(() => {
    spaceEvent = pressKey(input, ' ')
  })

  const snapshot = () => ({
    activeName: container
      .querySelector('.wait-palette-row[data-active="true"]')
      ?.getAttribute('aria-label'),
    toggledCandidates: onToggleCandidate.mock.calls.map(([candidate]) => ({
      id: candidate.id,
      title: candidate.title,
    })),
    spacePrevented: spaceEvent?.defaultPrevented,
  })
  expect(snapshot()).toEqual({
    activeName: 'PR #821 Publish an imaginary update',
    toggledCandidates: [
      { id: pullRequest.id, title: pullRequest.title },
      { id: pullRequest.id, title: pullRequest.title },
    ],
    spacePrevented: true,
  })
})

it.each([
  {
    description: 'candidate row',
    selector: '[role="option"][data-candidate-id="task-imaginary-plan"]',
  },
  {
    description: 'scope tab',
    selector: '.wait-palette-tab',
  },
])(
  'keeps the search field focused after pointer interaction with a $description',
  async ({ selector }) => {
    renderPalette()
    const input = container.querySelector<HTMLInputElement>(
      '[aria-label="Search sessions, tasks, issues, and pull requests"]',
    )
    const target = container.querySelector<HTMLElement>(selector)
    if (input === null) throw new Error('WaitPalette search was not rendered')
    if (target === null) throw new Error('Pointer target was not rendered')
    input.focus()

    await userEvent.click(target)

    expect(document.activeElement === input).toBe(true)
  },
)

it('types Space into a search before the arrows are used', () => {
  const onToggleCandidate = vi.fn<(candidate: WaitCandidate) => void>()
  renderPalette({
    activeCandidateId: task.id,
    onToggleCandidate,
    query: 'imaginary',
    candidates: [task],
  })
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

it('leaves Space activation to a focused non-candidate button', () => {
  const onToggleCandidate = vi.fn<(candidate: WaitCandidate) => void>()
  renderPalette({
    activeCandidateId: task.id,
    onToggleCandidate,
    selectedCandidates: [pullRequest],
  })
  const waitButton =
    container.querySelector<HTMLButtonElement>('.wait-palette-wait')
  if (waitButton === null) throw new Error('Wait button was not rendered')
  waitButton.focus()

  let spaceEvent: KeyboardEvent | undefined
  act(() => {
    spaceEvent = pressKey(waitButton, ' ')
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

it.each([
  ['composing keys', { isComposing: true }],
  ['keys that confirm a composition', { keyCode: 229 }],
])('ignores the palette operations of %s', (_name, ime) => {
  const onActiveCandidateChange = vi.fn<(id: string | null) => void>()
  const onToggleCandidate = vi.fn<(candidate: WaitCandidate) => void>()
  const onCancel = vi.fn<() => void>()
  const onWait = vi.fn<() => void>()
  renderPalette({
    activeCandidateId: task.id,
    selectedCandidates: [pullRequest],
    onActiveCandidateChange,
    onToggleCandidate,
    onCancel,
    onWait,
  })
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Search sessions, tasks, issues, and pull requests"]',
  )
  if (input === null) throw new Error('WaitPalette search was not rendered')

  let events: KeyboardEvent[] = []
  act(() => {
    events = [
      pressKey(input, 'ArrowDown', ime),
      pressKey(input, 'ArrowUp', ime),
      pressKey(input, ' ', ime),
      pressKey(input, 'Enter', ime),
      pressKey(input, 'Enter', { ...ime, metaKey: true }),
      pressKey(input, 'Tab', ime),
      pressKey(input, 'Tab', { ...ime, shiftKey: true }),
      pressKey(input, 'Escape', ime),
    ]
  })

  const snapshot = () => ({
    activeCandidateId:
      container
        .querySelector('.wait-palette-row[data-active="true"]')
        ?.getAttribute('data-candidate-id') ?? null,
    scope: container.querySelector('.wait-palette-tab[aria-pressed="true"]')
      ?.textContent,
    searchFocused: document.activeElement === input,
    activeChanges: onActiveCandidateChange.mock.calls,
    toggledCandidates: onToggleCandidate.mock.calls,
    cancelled: onCancel.mock.calls,
    waited: onWait.mock.calls,
    defaultPrevented: events.map((event) => event.defaultPrevented),
  })
  expect(snapshot()).toEqual({
    activeCandidateId: task.id,
    scope: 'All',
    searchFocused: true,
    activeChanges: [],
    toggledCandidates: [],
    cancelled: [],
    waited: [],
    defaultPrevented: [false, false, false, false, false, false, false, false],
  })
})

it('scrolls the active candidate row into view only when it changes', () => {
  previousScrollIntoView = Object.getOwnPropertyDescriptor(
    HTMLElement.prototype,
    'scrollIntoView',
  )
  scrollMethodStubbed = true
  const scrolled: unknown[] = []
  Object.defineProperty(HTMLElement.prototype, 'scrollIntoView', {
    configurable: true,
    value(this: HTMLElement, ...args: unknown[]) {
      scrolled.push([this.getAttribute('aria-label'), ...args])
    },
  })
  root = createRoot(container)
  act(() => {
    root?.render(<InteractivePalette onToggleCandidate={() => {}} />)
  })
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Search sessions, tasks, issues, and pull requests"]',
  )
  if (input === null) throw new Error('WaitPalette search was not rendered')

  act(() => {
    pressKey(input, 'ArrowDown')
  })
  // Renders again with new candidate arrays, as a session update does.
  act(() => {
    root?.render(<InteractivePalette onToggleCandidate={() => {}} />)
  })

  expect(scrolled).toEqual([
    ['tq-713 Outline a fictional feature', { block: 'nearest' }],
    ['Review an imaginary plan', { block: 'nearest' }],
  ])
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

it.each([
  {
    name: 'removes the last selected item on an empty search',
    props: {},
    init: {},
    expected: { removed: [task.id], defaultPrevented: true },
  },
  {
    name: 'keeps the items while the search has text',
    props: { query: 'imaginary' },
    init: {},
    expected: { removed: [], defaultPrevented: false },
  },
  {
    name: 'keeps the items during an IME composition',
    props: {},
    init: { isComposing: true },
    expected: { removed: [], defaultPrevented: false },
  },
  {
    name: 'keeps the items while the key is held down',
    props: {},
    init: { repeat: true },
    expected: { removed: [], defaultPrevented: false },
  },
  {
    name: 'keeps the items while saving',
    props: { isSubmitting: true },
    init: {},
    expected: { removed: [], defaultPrevented: false },
  },
  {
    name: 'does nothing when no item is selected',
    props: { selectedCandidates: [] },
    init: {},
    expected: { removed: [], defaultPrevented: false },
  },
])('Backspace $name', ({ props, init, expected }) => {
  const onRemoveCandidate = vi.fn<(candidate: WaitCandidate) => void>()
  renderPalette({
    selectedCandidates: [pullRequest, task],
    onRemoveCandidate,
    ...props,
  })
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Search sessions, tasks, issues, and pull requests"]',
  )
  if (input === null) throw new Error('WaitPalette search was not rendered')

  let event: KeyboardEvent | undefined
  act(() => {
    event = pressKey(input, 'Backspace', init)
  })

  const snapshot = () => ({
    removed: onRemoveCandidate.mock.calls.map(([candidate]) => candidate.id),
    defaultPrevented: event?.defaultPrevented,
  })
  expect(snapshot()).toEqual(expected)
})

it('keeps the items on a Backspace that confirms an IME composition', () => {
  const onRemoveCandidate = vi.fn<(candidate: WaitCandidate) => void>()
  renderPalette({ selectedCandidates: [task], onRemoveCandidate })
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Search sessions, tasks, issues, and pull requests"]',
  )
  if (input === null) throw new Error('WaitPalette search was not rendered')
  const event = new KeyboardEvent('keydown', {
    key: 'Backspace',
    bubbles: true,
    cancelable: true,
  })
  // Some browsers report the IME confirmation only through keyCode.
  Object.defineProperty(event, 'keyCode', { value: 229 })

  act(() => {
    input.dispatchEvent(event)
  })

  const snapshot = () => ({
    removed: onRemoveCandidate.mock.calls,
    defaultPrevented: event.defaultPrevented,
  })
  expect(snapshot()).toEqual({ removed: [], defaultPrevented: false })
})

it('keeps every candidate group when Tab is pressed on iPhone', () => {
  renderPalette({ isMobile: true })
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Search sessions, tasks, issues, and pull requests"]',
  )
  if (input === null) throw new Error('WaitPalette search was not rendered')

  act(() => {
    pressKey(input, 'Tab')
  })

  const snapshot = () =>
    Array.from(container.querySelectorAll('[role="option"]'), candidateName)
  expect(snapshot()).toEqual([
    'tq-713 Outline a fictional feature',
    'Review an imaginary plan',
  ])
})

it.each([
  { presses: 1, query: '', selected: 'Sessions', finalQuery: '' },
  { presses: 4, query: '', selected: 'All', finalQuery: '' },
  {
    presses: 1,
    query: '#imaginary',
    selected: 'Issues and PRs',
    finalQuery: 'imaginary',
  },
])(
  'Tab pressed $presses times with the search "$query" selects $selected',
  async ({ presses, query, selected, finalQuery }) => {
    function ScopePalette() {
      const [currentQuery, setQuery] = useState(query)
      return (
        <WaitPalette
          sessionTitle="Prepare an imaginary announcement"
          sessionTask={task}
          linkedSessionCount={2}
          candidates={[task, pullRequest]}
          query={currentQuery}
          onQueryChange={setQuery}
        />
      )
    }
    root = createRoot(container)
    act(() => {
      root?.render(<ScopePalette />)
    })

    await act(async () => {
      await userEvent.keyboard('{Tab}'.repeat(presses))
    })

    const input = container.querySelector<HTMLInputElement>(
      '[aria-label="Search sessions, tasks, issues, and pull requests"]',
    )
    const snapshot = () => ({
      selected: container.querySelector(
        '.wait-palette-tab[aria-pressed="true"]',
      )?.textContent,
      query: input?.value,
      inputFocused: document.activeElement === input,
    })
    expect(snapshot()).toEqual({
      selected,
      query: finalQuery,
      inputFocused: true,
    })
  },
)

it.each([
  {
    isMobile: false,
    expected: {
      tabs: ['All', 'Sessions', 'tq tasks #', 'Issues and PRs'],
      footer: 'Space Add⌫ RemoveTab Scope# tq taskWait for 1⌘↵',
    },
  },
  { isMobile: true, expected: { tabs: [], footer: 'Wait for 1' } },
])(
  'shows the scope tabs and key hints only off iPhone (mobile=$isMobile)',
  ({ isMobile, expected }) => {
    renderPalette({ isMobile, selectedCandidates: [task] })

    const snapshot = () => ({
      tabs: Array.from(
        container.querySelectorAll('.wait-palette-tab'),
        (tab) => tab.textContent,
      ),
      footer: container.querySelector('.wait-palette-footer')?.textContent,
    })
    expect(snapshot()).toEqual(expected)
  },
)

it.each([
  {
    name: 'the first row on an empty search',
    props: {},
    expected: ['tq-713 Outline a fictional feature'],
  },
  {
    name: 'the first row that is not selected',
    props: { selectedCandidates: [task] },
    expected: ['Review an imaginary plan'],
  },
  {
    name: 'no row while the search has text',
    props: { query: 'imaginary' },
    expected: [],
  },
  { name: 'no row on iPhone', props: { isMobile: true }, expected: [] },
])('shows Space on $name', ({ props, expected }) => {
  renderPalette(props)

  const snapshot = () =>
    Array.from(container.querySelectorAll('.wait-palette-row-space'), (hint) =>
      hint.closest('[role="option"]')?.getAttribute('aria-label'),
    )
  expect(snapshot()).toEqual(expected)
})

it('adds the next unselected row on each Space after opening', () => {
  root = createRoot(container)
  act(() => {
    root?.render(<SelectablePalette />)
  })
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Search sessions, tasks, issues, and pull requests"]',
  )
  if (input === null) throw new Error('WaitPalette search was not rendered')

  act(() => {
    pressKey(input, ' ')
  })
  act(() => {
    pressKey(input, ' ')
  })

  const snapshot = () =>
    Array.from(
      container.querySelectorAll('.wait-palette-chip-title'),
      (title) => title.textContent,
    )
  expect(snapshot()).toEqual(['tq-713', 'Review an imaginary plan'])
})

it('selects with the arrows and Space in a narrow window', () => {
  const onToggleCandidate = vi.fn<(candidate: WaitCandidate) => void>()
  root = createRoot(container)
  act(() => {
    root?.render(
      <InteractivePalette isMobile onToggleCandidate={onToggleCandidate} />,
    )
  })
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Search sessions, tasks, issues, and pull requests"]',
  )
  if (input === null) throw new Error('WaitPalette search was not rendered')

  act(() => {
    pressKey(input, 'ArrowDown')
  })
  act(() => {
    pressKey(input, ' ')
  })

  expect(
    onToggleCandidate.mock.calls.map(([candidate]) => candidate.id),
  ).toEqual([task.id])
})

it.each([
  { isMobile: true, query: '' },
  { isMobile: true, query: 'imaginary' },
  { isMobile: false, query: 'imaginary' },
])(
  'shows no active row after clicking a row twice (mobile=$isMobile, search "$query")',
  ({ isMobile, query }) => {
    root = createRoot(container)
    act(() => {
      root?.render(
        <InteractivePalette
          isMobile={isMobile}
          query={query}
          onToggleCandidate={() => {}}
        />,
      )
    })
    const row = container.querySelector<HTMLElement>(
      `[role="option"][data-candidate-id="${task.id}"]`,
    )
    if (row === null) throw new Error('Task candidate was not rendered')

    act(() => {
      row.click()
    })
    act(() => {
      row.click()
    })

    const snapshot = () => ({
      active: container.querySelectorAll('[data-active="true"]').length,
      hints: container.querySelectorAll('.wait-palette-row-space').length,
    })
    expect(snapshot()).toEqual({ active: 0, hints: 0 })
  },
)

it.each(['.wait-palette-chip-remove', '.wait-condition-trigger'])(
  'leaves Tab and Backspace alone while %s is focused',
  (selector) => {
    const onRemoveCandidate = vi.fn<(candidate: WaitCandidate) => void>()
    renderPalette({ selectedCandidates: [pullRequest], onRemoveCandidate })
    const target = container.querySelector<HTMLElement>(selector)
    if (target === null) throw new Error(`${selector} was not rendered`)
    target.focus()

    let tab: KeyboardEvent | undefined
    let backspace: KeyboardEvent | undefined
    act(() => {
      tab = pressKey(target, 'Tab')
      backspace = pressKey(target, 'Backspace')
    })

    const snapshot = () => ({
      removed: onRemoveCandidate.mock.calls,
      scope: container.querySelector('.wait-palette-tab[aria-pressed="true"]')
        ?.textContent,
      defaultPrevented: [tab?.defaultPrevented, backspace?.defaultPrevented],
    })
    expect(snapshot()).toEqual({
      removed: [],
      scope: 'All',
      defaultPrevented: [false, false],
    })
  },
)

it.each([
  { isMobile: false, searchFocused: true },
  { isMobile: true, searchFocused: false },
])(
  'returns to the search field after removing a chip only off iPhone (mobile=$isMobile)',
  async ({ isMobile, searchFocused }) => {
    renderPalette({
      isMobile,
      selectedCandidates: [pullRequest],
      onRemoveCandidate: () => {},
    })
    const remove = container.querySelector<HTMLButtonElement>(
      '.wait-palette-chip-remove',
    )
    if (remove === null) throw new Error('Remove button was not rendered')

    await userEvent.click(remove)

    expect(
      document.activeElement ===
        container.querySelector('.wait-palette-search input'),
    ).toBe(searchFocused)
  },
)

it('lists every scope after a desktop scope pick narrows to iPhone width', () => {
  renderPalette()
  const sessionsTab = Array.from(
    container.querySelectorAll<HTMLButtonElement>('.wait-palette-tab'),
  ).find((tab) => tab.textContent === 'Sessions')
  if (sessionsTab === undefined)
    throw new Error('Sessions tab was not rendered')
  act(() => {
    sessionsTab.click()
  })

  act(() => {
    root?.render(
      <WaitPalette
        isMobile
        sessionTitle="Prepare an imaginary announcement"
        sessionTask={task}
        linkedSessionCount={2}
        candidates={[]}
        relatedCandidates={[task, session]}
      />,
    )
  })

  expect(
    Array.from(container.querySelectorAll('[role="option"]'), candidateName),
  ).toEqual(['tq-713 Outline a fictional feature', 'Review an imaginary plan'])
})

it('stretches the Wait button at the widest width of the mobile layout', async () => {
  const { innerWidth, innerHeight } = window
  onTestFinished(() => page.viewport(innerWidth, innerHeight))
  await page.viewport(760, 844)
  renderPalette({ isMobile: true })

  const footer = container.querySelector('.wait-palette-footer')
  const button = container.querySelector('.wait-palette-wait')
  expect(button?.getBoundingClientRect().width).toBe(
    (footer?.clientWidth ?? 0) - 32,
  )
})

it.each([false, true])(
  'shows the no-task message without search or footer on mobile=%s',
  (isMobile) => {
    renderPalette({
      isMobile,
      sessionTask: null,
      candidates: [],
      relatedCandidates: [],
      recentCandidates: [],
    })

    const snapshot = () => ({
      searchCount: container.querySelectorAll('.wait-palette-search').length,
      footerCount: container.querySelectorAll('.wait-palette-footer').length,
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
    })
    expect(snapshot()).toEqual({
      searchCount: 0,
      footerCount: 0,
      chips: ['› Later until done…', 'Prepare an imaginary announcement'],
      heading: 'This session has no tq task',
      description:
        'What it waits for is saved on its tq task, so every session of that task waits with it. Create or link a task first.',
      cancelCount: isMobile ? 1 : 0,
    })
  },
)

it('closes the desktop no-task palette with Escape', async () => {
  const onCancel = vi.fn<() => void>()
  renderPalette({ sessionTask: null, onCancel })
  const dialog = container.querySelector<HTMLElement>('[role="dialog"]')
  if (dialog === null) throw new Error('WaitPalette dialog was not rendered')
  dialog.focus()

  await userEvent.keyboard('{Escape}')

  expect(onCancel.mock.calls).toEqual([[]])
})

it('closes the iPhone no-task palette with Cancel', async () => {
  const onCancel = vi.fn<() => void>()
  renderPalette({ isMobile: true, sessionTask: null, onCancel })
  const cancel = container.querySelector<HTMLButtonElement>(
    '.wait-palette-cancel',
  )
  if (cancel === null) throw new Error('Mobile Cancel was not rendered')

  await userEvent.click(cancel)

  expect(onCancel.mock.calls).toEqual([[]])
})
