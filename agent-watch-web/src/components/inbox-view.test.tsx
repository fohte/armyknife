import '#components/mobile-layout.css'

import { act, type ComponentProps, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import {
  AsyncActionFeedbackProvider,
  type AsyncActionOutcome,
  useAsyncActionStarter,
} from '#async-action-feedback'
import { InboxView } from '#components/inbox-view'
import { listInboxItems } from '#inbox-items'
import { type InboxSort, readInboxSort, writeInboxSort } from '#inbox-sort'
import type { Session, UntilDoneTarget, WaitingItem } from '#types'

let container: HTMLDivElement
let root: Root | null = null

const since = '2030-05-02T10:00:00.000Z'

const sessions: Session[] = [
  {
    id: 'sample-needs-action',
    category: 'needs_action',
    isPaused: false,
    kind: 'Question',
    title: 'Check the retry policy',
    preview: null,
    elapsedSeconds: 10,
    unread: true,
    task: null,
    repo: 'sample-org/service',
    project: 'web-app',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
    waitingItems: [{ kind: 'Question', since }],
  },
  {
    id: 'sample-later',
    category: 'later',
    isPaused: false,
    kind: 'Review',
    title: 'Review the changes',
    preview: null,
    elapsedSeconds: 20,
    unread: false,
    task: null,
    repo: 'sample-org/service',
    project: 'web-app',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
  },
  {
    id: 'sample-progress',
    category: 'in_progress',
    isPaused: false,
    kind: null,
    title: 'Add request metrics',
    preview: null,
    elapsedSeconds: 30,
    unread: false,
    task: null,
    repo: 'sample-org/metrics',
    project: 'web-app',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
  },
  {
    id: 'sample-done',
    category: 'done',
    isPaused: false,
    kind: null,
    title: 'Document request limits',
    preview: null,
    elapsedSeconds: 40,
    unread: false,
    task: null,
    repo: 'sample-org/service',
    project: 'web-app',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
  },
  {
    id: 'sample-other-project',
    category: 'needs_action',
    isPaused: false,
    kind: 'Error',
    title: 'Inspect worker output',
    preview: null,
    elapsedSeconds: 50,
    unread: true,
    task: null,
    repo: 'sample-org/worker',
    project: 'worker',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
    waitingItems: [{ kind: 'Error', since }],
  },
]

function InboxHarness({
  props,
}: {
  props: Partial<ComponentProps<typeof InboxView>>
}) {
  const [sortState, setSortState] = useState(() => readInboxSort())
  const handleSortChange = (sort: InboxSort) => {
    const storageAvailable = writeInboxSort(undefined, sort)
    setSortState({ sort, storageAvailable })
    props.onSortChange?.(sort)
  }

  return (
    <InboxView
      sessions={sessions}
      selectedId={null}
      loaded
      error={null}
      connectionError={null}
      lastUpdatedAt={new Date(2026, 0, 1, 22, 0).getTime()}
      onSelect={() => undefined}
      laterExpanded
      onToggleLater={() => undefined}
      onToggleToday={() => undefined}
      isMobile={false}
      doneExpanded
      onToggleDone={() => undefined}
      onCloseDone={() => undefined}
      {...props}
      sort={props.sort ?? sortState.sort}
      sortStorageAvailable={
        props.sortStorageAvailable ?? sortState.storageAvailable
      }
      onSortChange={handleSortChange}
    />
  )
}

function renderInbox(props: Partial<ComponentProps<typeof InboxView>> = {}) {
  root = createRoot(container)
  act(() => {
    root?.render(<InboxHarness props={props} />)
  })
}

function waitingSession(
  id: string,
  title = 'Wait for the integration check',
): Session {
  return {
    id,
    category: 'waiting',
    isPaused: false,
    kind: null,
    title,
    preview: null,
    waitingReason: 'Waiting for CI to finish',
    elapsedSeconds: 30,
    unread: false,
    task: null,
    repo: 'sample-org/service',
    project: 'web-app',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
  }
}

function laterSessionWithWait(
  id: string,
  title: string,
  targets: UntilDoneTarget[],
): Session {
  return {
    id,
    category: 'later',
    isPaused: false,
    kind: null,
    title,
    preview: null,
    elapsedSeconds: 30,
    unread: false,
    task: null,
    repo: 'sample-org/service',
    project: 'web-app',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
    untilDone: { waiting: true, taskId: 'fixture-wait-task', targets },
  }
}

function groupHeadings() {
  return Array.from(
    container.querySelectorAll('.inbox-item-group-heading'),
    (heading) => heading.textContent,
  )
}

// The titles of the item rows and of the Later and Done session rows.
function rowTitles() {
  return Array.from(
    container.querySelectorAll('.inbox-item-title, .session-title'),
    (title) => title.textContent,
  )
}

function sectionSnapshot() {
  return {
    headings: groupHeadings(),
    laterCount: container.querySelector('.later-section-count')?.textContent,
    doneCount: container.querySelector('.done-section-count')?.textContent,
    visibleTitles: rowTitles(),
    resultCount: container.querySelector('.inbox-filter-result-count')
      ?.textContent,
  }
}

function connectionSnapshot() {
  return {
    label: container.querySelector('.mobile-inbox-connection')?.textContent,
    dotClassName: container.querySelector('.mobile-inbox-connection-dot')
      ?.className,
  }
}

function foldedTodoCategorySnapshot() {
  return {
    headings: groupHeadings(),
    laterRow: container.querySelector('.later-collapsed-row')?.textContent,
    laterTitles: Array.from(
      container.querySelectorAll('.later-session-list .session-title'),
      (title) => title.textContent,
    ),
    doneRow: container.querySelector('.done-toggle')?.textContent,
    doneTitles: Array.from(
      container.querySelectorAll('.done-section .session-title'),
      (title) => title.textContent,
    ),
    todoLaterSectionExists: container.querySelector('.todo-later-row') !== null,
  }
}

function doneCloseAllSnapshot() {
  return {
    doneTitles: Array.from(
      container.querySelectorAll('.done-section .session-title'),
      (title) => title.textContent,
    ),
    closeAllDisabled: container.querySelector<HTMLButtonElement>(
      '.done-collapsed-row .inbox-close-all',
    )?.disabled,
  }
}

function collapsedRowsSnapshot() {
  const row = (selector: string) => {
    const element = container.querySelector(selector)
    return {
      text: element?.textContent,
      expanded: element?.getAttribute('aria-expanded'),
    }
  }
  return {
    later: row('.later-collapsed-row'),
    done: row('.done-toggle'),
    closeAllDisabled: container.querySelector<HTMLButtonElement>(
      '.done-collapsed-row .inbox-close-all',
    )?.disabled,
    visibleTitles: rowTitles(),
  }
}

function appliedFilterSnapshot() {
  return {
    dialogOpen: container.querySelector('[role="dialog"]') !== null,
    chips: container.querySelector('.inbox-filter-chips')?.textContent,
    headings: groupHeadings(),
    visibleTitles: rowTitles(),
  }
}

function submitFilterQuery(query: string) {
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Inbox filter query"]',
  )
  if (input === null) return
  const valueSetter = Reflect.getOwnPropertyDescriptor(
    HTMLInputElement.prototype,
    'value',
  )?.set
  if (valueSetter === undefined) return
  Reflect.apply(valueSetter, input, [query])
  input.dispatchEvent(new Event('input', { bubbles: true }))
  container
    .querySelector('form.inbox-filter-search-row')
    ?.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }))
}

function chipSnapshot() {
  return {
    chips: container.querySelector('.inbox-filter-chips')?.textContent,
    visibleTitles: rowTitles(),
  }
}

function dialogSnapshot() {
  return { isOpen: container.querySelector('[role="dialog"]') !== null }
}

function clickFilterOption(value: string) {
  const option = Array.from(
    container.querySelectorAll<HTMLLabelElement>('.inbox-filter-option'),
  ).find((label) => label.textContent.startsWith(value))
  option?.querySelector('input')?.click()
}

function slashInputSnapshot(event: KeyboardEvent) {
  return {
    defaultPrevented: event.defaultPrevented,
    ...dialogSnapshot(),
  }
}

function checkboxSnapshot() {
  return {
    query: container.querySelector<HTMLInputElement>(
      '[aria-label="Inbox filter query"]',
    )?.value,
    reviewChecked: Array.from(
      container.querySelectorAll<HTMLLabelElement>('.inbox-filter-option'),
    )
      .find((label) => label.textContent.startsWith('Review'))
      ?.querySelector<HTMLInputElement>('input')?.checked,
    ...dialogSnapshot(),
  }
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  localStorage.removeItem('agent-watch-web:inbox-sort')
  container = document.createElement('div')
  document.body.append(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.unstubAllGlobals()
  vi.useRealTimers()
})

it('filters each inbox section and updates the visible counts', () => {
  renderInbox({ filterQuery: 'project:web-app' })

  expect(sectionSnapshot()).toEqual({
    headings: ['Others1'],
    laterCount: '1',
    doneCount: '1',
    visibleTitles: [
      'Check the retry policy',
      'Review the changes',
      'Document request limits',
    ],
    resultCount: '1 of 2',
  })
})

it.each([
  ['desktop', false],
  ['phone', true],
] as const)(
  'leaves working and waiting sessions out of the %s Inbox',
  (_layout, isMobile) => {
    renderInbox({
      sessions: [...sessions, waitingSession('sample-waiting')],
      isMobile,
    })

    expect(sectionSnapshot()).toEqual({
      headings: ['Others2'],
      laterCount: '1',
      doneCount: '1',
      visibleTitles: [
        'Check the retry policy',
        'Inspect worker output',
        'Review the changes',
        'Document request limits',
      ],
    })
  },
)

it.each([
  {
    name: 'every session is working or waiting',
    listed: [],
    filterQuery: '',
    expected: 'No sessions to show.',
  },
  {
    name: 'the filter matches only a waiting session',
    listed: sessions,
    filterQuery: 'project:pipeline',
    expected: 'No sessions match these filters.',
  },
])('shows "$expected" when $name', ({ listed, filterQuery, expected }) => {
  renderInbox({
    sessions: [
      ...listed,
      { ...waitingSession('sample-waiting'), project: 'pipeline' },
    ],
    filterQuery,
  })

  expect(container.querySelector('.load-message')?.textContent).toEqual(
    expected,
  )
})

it.each([
  ['desktop', false],
  ['phone', true],
] as const)(
  'folds Later and Done into one row each in the %s Inbox',
  (_layout, isMobile) => {
    renderInbox({ isMobile, laterExpanded: false, doneExpanded: false })

    expect(collapsedRowsSnapshot()).toEqual({
      later: { text: 'Later1Next activity ▸', expanded: 'false' },
      done: { text: 'Done1▸', expanded: 'false' },
      closeAllDisabled: false,
      visibleTitles: ['Check the retry policy', 'Inspect worker output'],
    })
  },
)

it('marks the opened Later and Done rows', () => {
  renderInbox()

  expect(collapsedRowsSnapshot()).toEqual({
    later: { text: 'Later1Next activity ▾', expanded: 'true' },
    done: { text: 'Done1▾', expanded: 'true' },
    closeAllDisabled: false,
    visibleTitles: [
      'Check the retry policy',
      'Inspect worker output',
      'Review the changes',
      'Document request limits',
    ],
  })
})

it('shows no return time or chevron on an empty Later row', () => {
  renderInbox({ sessions: [], laterExpanded: false, doneExpanded: false })

  expect(collapsedRowsSnapshot()).toEqual({
    later: { text: 'Later0', expanded: 'false' },
    done: { text: 'Done0▸', expanded: 'false' },
    closeAllDisabled: true,
    visibleTitles: [],
  })
})

it('shows wait groups before timed Later sessions', () => {
  const pullRequest: UntilDoneTarget = {
    id: 'https://example.test/org/service/pull/6817',
    kind: 'github_pull_request',
    reference: 'https://example.test/org/service/pull/6817',
    title: 'Retry uploads after a rate limit',
    url: 'https://example.test/org/service/pull/6817',
    state: 'resolved',
  }
  const task: UntilDoneTarget = {
    id: 'fixture-task-6818',
    kind: 'tq_task',
    reference: '6818',
    title: 'Set a retry limit',
    url: null,
    state: 'waiting',
  }
  renderInbox({
    sessions: [
      laterSessionWithWait('sample-wait-group', 'Continue after the check', [
        pullRequest,
        task,
      ]),
      laterSessionWithWait(
        'sample-wait-group-secondary',
        'Add retry coverage',
        [pullRequest, task],
      ),
      {
        ...laterSessionWithWait(
          'sample-timed-later',
          'Check the next window',
          [],
        ),
        untilDone: { waiting: false, targets: [] },
      },
    ],
  })

  const snapshot = () => ({
    groups: Array.from(container.querySelectorAll('.later-group'), (group) => ({
      label: group.getAttribute('aria-label'),
      targets: Array.from(
        group.querySelectorAll('.later-group-item'),
        (item) => ({
          reference: item.querySelector('.later-group-reference')?.textContent,
          state: item.querySelector('.later-group-state')?.textContent,
          href: item.querySelector('.later-group-link')?.getAttribute('href'),
        }),
      ),
      sessionTitles: Array.from(
        group.querySelectorAll('.session-title'),
        (title) => title.textContent,
      ),
      sessionCount: group.querySelector('.later-group-session-count')
        ?.textContent,
    })),
    laterContentOrder: Array.from(
      container.querySelectorAll('.later-group, .later-session-list'),
      (element) =>
        element.classList.contains('later-group')
          ? 'wait-group'
          : 'timed-later',
    ),
    timedLaterTitles: Array.from(
      container.querySelectorAll('.later-session-list .session-title'),
      (title) => title.textContent,
    ),
  })

  expect(snapshot()).toEqual({
    groups: [
      {
        label: 'Waiting for tq-6818',
        targets: [
          {
            reference: 'tq-6818',
            state: 'Waiting',
            href: 'https://tq.fohte.net/tasks/fixture-task-6818',
          },
        ],
        sessionTitles: ['Continue after the check', 'Add retry coverage'],
        sessionCount: '2 sessions',
      },
    ],
    laterContentOrder: ['wait-group', 'timed-later'],
    timedLaterTitles: ['Check the next window'],
  })
})

it('shows a multi-target session in each target-specific Later group', () => {
  const pullRequest: UntilDoneTarget = {
    id: 'https://example.test/fixture-org/service/pull/68',
    kind: 'github_pull_request',
    reference: 'https://example.test/fixture-org/service/pull/68',
    title: 'Update the retry policy',
    url: 'https://example.test/fixture-org/service/pull/68',
    state: 'waiting',
  }
  const issue: UntilDoneTarget = {
    id: 'https://example.test/fixture-org/service/issues/42',
    kind: 'github_issue',
    reference: 'https://example.test/fixture-org/service/issues/42',
    title: 'Document delivery behavior',
    url: 'https://example.test/fixture-org/service/issues/42',
    state: 'waiting',
  }
  renderInbox({
    sessions: [
      laterSessionWithWait('sample-pr-wait', 'Review the retry policy', [
        pullRequest,
      ]),
      laterSessionWithWait(
        'sample-pr-and-issue-wait',
        'Review and document the change',
        [pullRequest, issue],
      ),
    ],
  })

  const snapshot = () =>
    Array.from(container.querySelectorAll('.later-group'), (group) => ({
      label: group.getAttribute('aria-label'),
      state: group.querySelector('.later-group-state')?.textContent,
      sessions: Array.from(
        group.querySelectorAll('.session-title'),
        (title) => title.textContent,
      ),
    }))

  expect(snapshot()).toEqual([
    {
      label: 'Waiting for PR #68',
      state: 'Waiting',
      sessions: ['Review the retry policy', 'Review and document the change'],
    },
    {
      label: 'Waiting for issue #42',
      state: 'Waiting',
      sessions: ['Review and document the change'],
    },
  ])
})

it('counts aliases of the same waiting target once in its Later group', () => {
  const taskByNumber: UntilDoneTarget = {
    id: 'fixture-task-42',
    kind: 'tq_task',
    reference: '42',
    title: 'Set a retry limit',
    url: null,
    state: 'waiting',
  }
  const taskById: UntilDoneTarget = {
    ...taskByNumber,
    reference: '00000000-0000-4000-8000-000000000042',
  }
  renderInbox({
    sessions: [
      laterSessionWithWait(
        'sample-aliased-task-wait',
        'Review the retry limit',
        [taskByNumber, taskById],
      ),
    ],
  })

  const snapshot = () =>
    Array.from(container.querySelectorAll('.later-group'), (group) => ({
      label: group.getAttribute('aria-label'),
      targetCount: group.querySelectorAll('.later-group-item').length,
      targetReference: group.querySelector('.later-group-reference')
        ?.textContent,
      sessionTitles: Array.from(
        group.querySelectorAll('.session-title'),
        (title) => title.textContent,
      ),
      sessionCount: group.querySelector('.later-group-session-count')
        ?.textContent,
    }))

  expect(snapshot()).toEqual([
    {
      label: 'Waiting for tq-42',
      targetCount: 1,
      targetReference: 'tq-42',
      sessionTitles: ['Review the retry limit'],
      sessionCount: '1 session',
    },
  ])
})

it('disambiguates same-number pull requests from different repositories', () => {
  const firstPullRequest: UntilDoneTarget = {
    id: 'https://example.test/fixture-org/alpha/pull/12',
    kind: 'github_pull_request',
    reference: 'https://example.test/fixture-org/alpha/pull/12',
    title: 'Update the alpha service',
    url: 'https://example.test/fixture-org/alpha/pull/12',
    state: 'waiting',
  }
  const secondPullRequest: UntilDoneTarget = {
    id: 'https://example.test/fixture-org/beta/pull/12',
    kind: 'github_pull_request',
    reference: 'https://example.test/fixture-org/beta/pull/12',
    title: 'Update the beta service',
    url: 'https://example.test/fixture-org/beta/pull/12',
    state: 'waiting',
  }
  renderInbox({
    sessions: [
      laterSessionWithWait('sample-duplicate-pr-wait', 'Review both changes', [
        firstPullRequest,
        secondPullRequest,
      ]),
    ],
  })

  const snapshot = () => ({
    groups: Array.from(container.querySelectorAll('.later-group'), (group) => ({
      label: group.getAttribute('aria-label'),
      reference: group.querySelector('.later-group-reference')?.textContent,
    })),
  })

  expect(snapshot()).toEqual({
    groups: [
      {
        label: 'Waiting for PR #12 (fixture-org/alpha)',
        reference: 'PR #12 (fixture-org/alpha)',
      },
      {
        label: 'Waiting for PR #12 (fixture-org/beta)',
        reference: 'PR #12 (fixture-org/beta)',
      },
    ],
  })
})

it('keeps project headings inside wait groups when Inbox uses project sort', () => {
  const target: UntilDoneTarget = {
    id: 'https://example.test/org/service/issues/6821',
    kind: 'github_issue',
    reference: 'https://example.test/org/service/issues/6821',
    title: 'Track retry behavior',
    url: 'https://example.test/org/service/issues/6821',
    state: 'waiting',
  }

  renderInbox({
    sessions: [
      {
        ...laterSessionWithWait(
          'sample-zeta-wait',
          'Update zeta retry handling',
          [target],
        ),
        project: 'zeta',
      },
      {
        ...laterSessionWithWait(
          'sample-alpha-wait',
          'Update alpha retry handling',
          [target],
        ),
        project: 'alpha',
      },
    ],
    sort: 'project',
  })

  const snapshot = () =>
    Array.from(
      container.querySelectorAll('.later-group-project'),
      (projectGroup) => ({
        project: projectGroup.querySelector('.inbox-project-heading')
          ?.textContent,
        sessions: Array.from(
          projectGroup.querySelectorAll('.session-title'),
          (title) => title.textContent,
        ),
      }),
    )

  expect(snapshot()).toEqual([
    { project: 'alpha', sessions: ['Update alpha retry handling'] },
    { project: 'zeta', sessions: ['Update zeta retry handling'] },
  ])
})

it.each<{
  name: string
  outcome: 'failed' | 'resumed'
  state: UntilDoneTarget['state']
  note: string
  isFailed: boolean
}>([
  {
    name: 'failed',
    outcome: 'failed',
    state: 'failed',
    note: 'PR #6820 was closed without merging · Wait failed',
    isFailed: true,
  },
  {
    name: 'finished',
    outcome: 'resumed',
    state: 'resolved',
    note: 'PR #6820 was merged',
    isFailed: false,
  },
])(
  'notes why a $name wait is back in the Inbox',
  ({ outcome, state, note, isFailed }) => {
    const target: UntilDoneTarget = {
      id: 'https://example.test/org/service/pull/6820',
      kind: 'github_pull_request',
      reference: 'https://example.test/org/service/pull/6820',
      title: 'Handle a retry limit',
      url: 'https://example.test/org/service/pull/6820',
      state,
    }
    const returnedSession: Session = {
      ...waitingSession('sample-ended-wait', 'Review the change'),
      category: 'needs_action',
      waitingItems: [{ kind: 'Question', since }],
      untilDoneNeedsAction: true,
      untilDoneResult: {
        outcome,
        taskId: 'fixture-wait-task',
        targets: [target],
        occurredAt: '2030-05-02T10:00:00.000Z',
        reason: 'The pull request closed before merging.',
      },
    }

    renderInbox({ sessions: [returnedSession] })

    const snapshot = () => {
      const line = container.querySelector('.inbox-item-note')
      return {
        titles: rowTitles(),
        note: line?.textContent,
        isFailed: line?.classList.contains('is-failed'),
      }
    }

    expect(snapshot()).toEqual({
      titles: ['Review the change'],
      note,
      isFailed,
    })
  },
)

it('keeps Inbox categories and groups their sessions by project when selected', () => {
  renderInbox()

  const trigger = container.querySelector<HTMLButtonElement>(
    '[aria-label="Sort Updated"]',
  )
  if (trigger === null) throw new Error('Expected sort trigger')
  act(() => {
    trigger.click()
  })
  const projectOption = Array.from(
    container.querySelectorAll<HTMLButtonElement>('[role="menuitemradio"]'),
  ).find((option) => option.textContent.includes('Project'))
  if (projectOption === undefined) throw new Error('Expected Project option')
  act(() => {
    projectOption.click()
  })

  const projectSortSnapshot = () => ({
    headings: groupHeadings(),
    projectHeadings: Array.from(
      container.querySelectorAll('.inbox-project-heading'),
      (heading) => heading.textContent,
    ),
    categorySessionCounts: [
      container.querySelectorAll('.inbox-item-group .session-row').length,
      container.querySelectorAll('.done-section .session-row').length,
      container.querySelectorAll('.later-session-list .session-row').length,
    ],
    savedSort: localStorage.getItem('agent-watch-web:inbox-sort'),
  })
  expect(projectSortSnapshot()).toEqual({
    headings: ['Others2'],
    projectHeadings: ['web-app', 'worker', 'web-app', 'web-app'],
    categorySessionCounts: [2, 1, 1],
    savedSort: 'project',
  })
})

it('saves and restores the selected sort from the iPhone sheet', () => {
  renderInbox({ isMobile: true })

  const initialTrigger = container.querySelector<HTMLButtonElement>(
    '[aria-label="Sort Updated"]',
  )
  if (initialTrigger === null) throw new Error('Expected sort trigger')
  act(() => {
    initialTrigger.click()
  })

  const priorityOption = Array.from(
    container.querySelectorAll<HTMLButtonElement>(
      '.inbox-sort-sheet [role="menuitemradio"]',
    ),
  ).find((option) => option.textContent.includes('Priority'))
  if (priorityOption === undefined) throw new Error('Expected Priority option')
  const openedDialog = container.querySelector(
    '[role="dialog"][aria-label="Sort"]',
  )
  act(() => {
    priorityOption.click()
  })

  const afterSelection = {
    dialogOpen:
      container.querySelector('[role="dialog"][aria-label="Sort"]') !== null,
    triggerLabel: container
      .querySelector<HTMLButtonElement>('[aria-label="Sort Priority"]')
      ?.getAttribute('aria-label'),
    savedSort: localStorage.getItem('agent-watch-web:inbox-sort'),
  }

  act(() => root?.unmount())
  root = null
  renderInbox({ isMobile: true })

  const restoredTrigger = container.querySelector<HTMLButtonElement>(
    '[aria-label="Sort Priority"]',
  )
  if (restoredTrigger === null)
    throw new Error('Expected restored sort trigger')
  act(() => {
    restoredTrigger.click()
  })
  const selectedOption = container.querySelector<HTMLButtonElement>(
    '.inbox-sort-sheet [role="menuitemradio"][aria-checked="true"]',
  )
  if (selectedOption === null) throw new Error('Expected selected sort option')
  const cancelButton =
    container.querySelector<HTMLButtonElement>('.inbox-sort-cancel')
  if (cancelButton === null) throw new Error('Expected Cancel button')
  act(() => {
    cancelButton.click()
  })

  const snapshot = () => ({
    openedDialog: openedDialog !== null,
    afterSelection,
    restoredSort: restoredTrigger.getAttribute('aria-label'),
    restoredSelectedOption: selectedOption.textContent.trim(),
    closedByCancel:
      container.querySelector('[role="dialog"][aria-label="Sort"]') === null,
  })
  expect(snapshot()).toEqual({
    openedDialog: true,
    afterSelection: {
      dialogOpen: false,
      triggerLabel: 'Sort Priority',
      savedSort: 'priority',
    },
    restoredSort: 'Sort Priority',
    restoredSelectedOption: 'Prioritytq priority, then newest',
    closedByCancel: true,
  })
})

it('shows folded to-dos in their session categories without adding counts', () => {
  const laterSession = sessions.at(1)
  if (laterSession === undefined) {
    throw new Error('Expected a later session')
  }
  const doneSession = sessions.at(3)
  if (doneSession === undefined) {
    throw new Error('Expected a done session')
  }
  renderInbox({
    sessions: [
      ...sessions,
      {
        ...laterSession,
        id: 'folded-later-session',
        todoLaterCount: 2,
        todoLaterTitle: 'Check delivery status',
      },
      {
        ...laterSession,
        id: 'folded-later-session-secondary',
        todoLaterCount: 3,
        todoLaterTitle: 'Check the backup route',
      },
      {
        ...doneSession,
        id: 'folded-done-session',
        todoLaterCount: 1,
        todoLaterTitle: 'Review the alert sound',
      },
      {
        ...doneSession,
        id: 'folded-done-session-secondary',
        todoLaterCount: 2,
        todoLaterTitle: 'Review the backup route',
      },
    ],
    isMobile: true,
  })

  expect(foldedTodoCategorySnapshot()).toEqual({
    headings: ['Others2'],
    laterRow: 'Later3Next activity ▾',
    laterTitles: [
      'Review the changes',
      'Review the changes',
      'Review the changes',
    ],
    doneRow: 'Done3▾',
    doneTitles: [
      'Document request limits',
      'Document request limits',
      'Document request limits',
    ],
    todoLaterSectionExists: false,
  })
})

it('keeps folded-to-do sessions in Done out of Close all', () => {
  const doneSession = sessions.at(3)
  if (doneSession === undefined) {
    throw new Error('Expected a done session')
  }
  renderInbox({
    sessions: [
      {
        ...doneSession,
        id: 'folded-done-session',
        todoLaterCount: 1,
        todoLaterTitle: 'Review the alert sound',
      },
    ],
  })

  expect(doneCloseAllSnapshot()).toEqual({
    doneTitles: ['Document request limits'],
    closeAllDisabled: true,
  })
})

it('labels a folded to-do in the desktop session preview', () => {
  const doneSession = sessions.at(3)
  if (doneSession === undefined) {
    throw new Error('Expected a done session')
  }
  renderInbox({
    sessions: [
      {
        ...doneSession,
        id: 'folded-todo-session',
        todoLaterCount: 1,
        todoLaterTitle: 'Check the alert sound',
      },
    ],
  })

  expect(
    Array.from(
      container.querySelectorAll('.done-section .session-preview'),
      (preview) => preview.textContent,
    ),
  ).toEqual(['To-do · later · Check the alert sound'])
})

// One starred session with two items, one other session with an item, and
// sessions without anything to answer.
function sessionsWithItems(): Session[] {
  const needsAction = (
    id: string,
    title: string,
    waitingItems: WaitingItem[],
  ): Session => ({
    ...waitingSession(id, title),
    category: 'needs_action',
    waitingItems,
  })
  return [
    needsAction('sample-other', 'Rename the worker', [
      { kind: 'Question', since: '2030-05-02T11:30:00.000Z' },
    ]),
    {
      ...needsAction('sample-starred', 'Rework the retry policy', [
        {
          kind: 'Todo',
          title: 'Check the staging page',
          since: '2030-05-02T10:00:00.000Z',
          seq: 4,
        },
        {
          kind: 'Approve',
          tool: 'Bash',
          since: '2030-05-02T11:59:30.000Z',
          requestId: 'sample-request',
        },
      ]),
      isToday: true,
    },
    needsAction('sample-stopped', 'Look into the timeout', [
      { kind: 'Stopped', since: '2030-05-02T11:00:00.000Z' },
    ]),
    { ...waitingSession('sample-no-items'), category: 'needs_action' },
  ]
}

it.each([
  ['desktop', false],
  ['phone', true],
] as const)(
  'lists one row per waiting item under Starred and Others in the %s Inbox',
  (_layout, isMobile) => {
    vi.useFakeTimers({ now: new Date('2030-05-02T12:00:00.000Z') })
    renderInbox({ sessions: sessionsWithItems(), isMobile })

    const snapshot = () =>
      Array.from(container.querySelectorAll('.inbox-item-group'), (group) => ({
        label: group.getAttribute('aria-label'),
        heading: group.querySelector('h2')?.textContent,
        rows: Array.from(group.querySelectorAll('.inbox-item-row'), (row) =>
          ['kind', 'title', 'origin', 'age'].map(
            (part) => row.querySelector(`.inbox-item-${part}`)?.textContent,
          ),
        ),
      }))
    expect(snapshot()).toEqual([
      {
        label: 'Starred',
        heading: 'Starred2',
        rows: [
          ['Approve', 'Run Bash', 'Rework the retry policy · service', '30s'],
          [
            'To-do',
            'Check the staging page',
            'Rework the retry policy · service',
            '2h',
          ],
        ],
      },
      {
        label: 'Others',
        heading: 'Others1',
        rows: [
          [
            'Question',
            'Rename the worker',
            'Rename the worker · service',
            '30m',
          ],
        ],
      },
    ])
  },
)

it('selects one item of a session, and none without its key', () => {
  const listed = sessionsWithItems()
  const selectedTitles = (selectedGroupId: string | null) => {
    renderInbox({
      sessions: listed,
      selectedId: 'sample-starred',
      selectedGroupId,
    })
    const titles = Array.from(
      container.querySelectorAll('[aria-current="true"] .inbox-item-title'),
      (title) => title.textContent,
    )
    act(() => root?.unmount())
    root = null
    return titles
  }
  const keys = listInboxItems(listed).map(({ key }) => key)

  // The keys are those of the other session, the to-do, and the approval.
  expect([null, ...keys].map(selectedTitles)).toEqual([
    [],
    [],
    ['Check the staging page'],
    ['Run Bash'],
  ])
})

const pullRequestsToMerge: NonNullable<Session['pullRequests']> = [
  {
    number: 12,
    state: 'Open',
    owner: 'sample-org',
    repo: 'service',
    title: 'Limit the retries',
    readyToMergeSince: since,
  },
]

it.each<{ section: string; owner: Session; rowGroupId: string | null }>([
  {
    section: 'Done',
    owner: { ...waitingSession('sample-pr'), category: 'done' },
    rowGroupId: null,
  },
  {
    section: 'ungrouped Later',
    owner: laterSessionWithWait(
      'sample-pr',
      'Wait for the integration check',
      [],
    ),
    rowGroupId: null,
  },
  {
    section: 'grouped Later',
    owner: laterSessionWithWait('sample-pr', 'Wait for the integration check', [
      {
        id: 'sample-target',
        kind: 'tq_task',
        reference: 'sample-target',
        title: 'Sample task',
        url: null,
        state: 'waiting',
      },
    ]),
    rowGroupId: 'sample-target',
  },
])(
  'marks either the Merge row or the $section row of its session',
  ({ owner, rowGroupId }) => {
    const sessionsToRender = [{ ...owner, pullRequests: pullRequestsToMerge }]
    const selectedTitles = (selectedGroupId: string | null) => {
      renderInbox({
        sessions: sessionsToRender,
        selectedId: owner.id,
        selectedGroupId,
      })
      const titles = Array.from(
        container.querySelectorAll(
          '[aria-current="true"] :is(.inbox-item-title, .session-title)',
        ),
        (title) => title.textContent,
      )
      act(() => root?.unmount())
      root = null
      return titles
    }
    const itemKeys = listInboxItems(sessionsToRender).map(({ key }) => key)

    expect([...itemKeys, rowGroupId].map(selectedTitles)).toEqual([
      ['PR #12 Limit the retries'],
      ['Wait for the integration check'],
    ])
  },
)

it('leaves the wait result off the Merge row', () => {
  renderInbox({
    sessions: [
      {
        ...waitingSession('sample-pr'),
        category: 'needs_action',
        untilDoneNeedsAction: true,
        untilDoneResult: {
          outcome: 'failed',
          taskId: 'sample-wait',
          targets: [],
          occurredAt: since,
          reason: 'The sample request was closed without merging.',
        },
        pullRequests: pullRequestsToMerge,
      },
    ],
  })

  const snapshot = () => ({
    titles: rowTitles(),
    notes: Array.from(
      container.querySelectorAll('.inbox-item-note'),
      (note) => note.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    titles: ['PR #12 Limit the retries'],
    notes: [],
  })
})

it('selects a clicked row by its session and item key', () => {
  const listed = sessionsWithItems()
  const onSelect = vi.fn()
  renderInbox({ sessions: listed, onSelect })

  act(() => {
    for (const row of container.querySelectorAll<HTMLButtonElement>(
      '.inbox-item-group [data-session-row]',
    )) {
      row.click()
    }
  })

  const [otherKey, todoKey, approveKey] = listInboxItems(listed).map(
    ({ key }) => key,
  )
  expect(onSelect.mock.calls).toEqual([
    ['sample-starred', approveKey],
    ['sample-starred', todoKey],
    ['sample-other', otherKey],
  ])
})

it('counts every item in the title and the matching ones by the filter', () => {
  renderInbox({ sessions: sessionsWithItems(), filterQuery: 'kind:to-do' })

  const snapshot = () => ({
    inboxTitle: container.querySelector('#inbox-title')?.textContent,
    ...sectionSnapshot(),
  })
  expect(snapshot()).toEqual({
    inboxTitle: 'Inbox 3',
    headings: ['Starred1'],
    laterCount: '0',
    doneCount: '0',
    visibleTitles: ['Check the staging page'],
    resultCount: '1 of 3',
  })
})

it('shows only the Inbox shortcuts in the footer', () => {
  renderInbox()

  expect(
    Array.from(
      container.querySelectorAll('.inbox-footer > span'),
      (shortcut) => shortcut.textContent,
    ),
  ).toEqual(['j k Move', 'E Close'])
})

it.each([
  ['desktop', false],
  ['phone', true],
] as const)('keeps quick actions out of %s Inbox rows', (_layout, isMobile) => {
  renderInbox({ isMobile })

  expect(container.querySelectorAll('.session-row-actions').length).toEqual(0)
})

it.each<{ row: string; session: Partial<Session>; label: string }>([
  {
    row: 'item row of a finished session',
    session: {
      category: 'done',
      pullRequests: [
        {
          number: 12,
          state: 'Open',
          owner: 'sample-org',
          repo: 'service',
          title: 'Limit the retries',
          readyToMergeSince: since,
        },
      ],
    },
    label: 'Close',
  },
  { row: 'Done row', session: { category: 'done' }, label: 'Close' },
  { row: 'Later row', session: { category: 'later' }, label: 'Close session…' },
  {
    row: 'item row of a waiting question',
    session: {
      category: 'needs_action',
      waitingItems: [{ kind: 'Question', since }],
    },
    label: 'Close session…',
  },
])('offers only $label in the sheet of the $row', ({ session, label }) => {
  renderInbox({
    sessions: [{ ...waitingSession('sample-row'), ...session }],
    isMobile: true,
    onCloseSession: () => undefined,
  })

  act(() => {
    container
      .querySelector('[data-session-row]')
      ?.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true }))
  })

  expect(
    Array.from(
      document.querySelectorAll('[aria-label="Session actions"] button'),
      (button) => button.textContent,
    ),
  ).toEqual([label, 'Cancel'])
})

it.each([
  {
    name: 'nothing waits',
    props: { isMobile: true },
    expected: {
      message: 'Nothing is waiting for you.',
      starred: ['Rework the resend'],
      loadMessages: [],
    },
  },
  {
    name: 'there is no session at all',
    props: { isMobile: true, sessions: [] },
    expected: {
      message: 'Nothing is waiting for you.',
      starred: [],
      loadMessages: [],
    },
  },
  {
    name: 'a filter hides every item',
    props: { isMobile: true, sessions, filterQuery: 'project:absent' },
    expected: {
      message: undefined,
      starred: [],
      loadMessages: ['No sessions match these filters.'],
    },
  },
  {
    name: 'the sessions are still loading',
    props: { isMobile: true, sessions: [], loaded: false },
    expected: {
      message: undefined,
      starred: [],
      loadMessages: ['Loading sessions…'],
    },
  },
  {
    name: 'a desktop has no session',
    props: { isMobile: false, sessions: [] },
    expected: {
      message: undefined,
      starred: [],
      loadMessages: ['No sessions to show.'],
    },
  },
])(
  'decides whether the list shows the empty state when $name',
  ({ props, expected }) => {
    renderInbox({
      sessions: [
        {
          ...waitingSession('sample-starred', 'Rework the resend'),
          isToday: true,
        },
      ],
      ...props,
    })

    const snapshot = () => ({
      message: container.querySelector('.inbox-empty-message')?.textContent,
      starred: Array.from(
        container.querySelectorAll('.inbox-empty-row-title'),
        (title) => title.textContent,
      ),
      loadMessages: Array.from(
        container.querySelectorAll('.load-message'),
        (message) => message.textContent,
      ),
    })
    expect(snapshot()).toEqual(expected)
  },
)

it('opens a starred session from the empty state of the phone list', () => {
  const onSelect = vi.fn()
  renderInbox({
    isMobile: true,
    onSelect,
    sessions: [{ ...waitingSession('sample-starred'), isToday: true }],
  })

  act(() => {
    container.querySelector<HTMLButtonElement>('.inbox-empty-row')?.click()
  })

  expect(onSelect.mock.calls).toEqual([['sample-starred']])
})

it('draws the empty state at its phone size inside the iPhone shell', () => {
  container.className = 'agent-watch-shell'
  container.setAttribute('data-layout', 'mobile')
  renderInbox({ isMobile: true, sessions: [] })

  const styleOf = (selector: string) => {
    const element = container.querySelector(selector)
    if (element === null) throw new Error(`${selector} was not rendered`)
    return getComputedStyle(element)
  }
  const snapshot = () => ({
    padding: styleOf('.inbox-empty-pane').padding,
    fontSize: styleOf('.inbox-empty-pane').fontSize,
    messageMarginBottom: styleOf('.inbox-empty-message').marginBottom,
  })
  expect(snapshot()).toEqual({
    padding: '20px 16px',
    fontSize: '15px',
    messageMarginBottom: '18px',
  })
})

it('places the mobile connection after the brand and before header actions', () => {
  renderInbox({ isMobile: true })

  const brand = container.querySelector('.mobile-inbox-brand')
  const dot = container.querySelector('.mobile-inbox-connection-dot')
  const headerSnapshot = () => ({
    children: Array.from(brand?.children ?? []).map((child) =>
      child.classList.contains('brand-mark')
        ? 'brand mark'
        : child.classList.contains('mobile-inbox-connection')
          ? 'connection status'
          : child.classList.contains('mobile-nav-actions')
            ? 'header actions'
            : child.textContent,
    ),
    connectionDotBorderRadius:
      dot === null ? null : getComputedStyle(dot).borderRadius,
  })

  expect(headerSnapshot()).toEqual({
    children: [
      'brand mark',
      'agent watch',
      'connection status',
      'header actions',
    ],
    connectionDotBorderRadius: '50%',
  })
})

it('keeps the iPhone inbox brand below the safe area', () => {
  container.className = 'agent-watch-shell'
  container.setAttribute('data-layout', 'mobile')
  renderInbox({ isMobile: true })

  const brand = container.querySelector('.mobile-inbox-brand')
  if (brand === null) throw new Error('Expected the mobile inbox brand')

  expect(getComputedStyle(brand).paddingTop).toEqual('8px')
})

it('shows the connection time while the iPhone inbox is connected', () => {
  renderInbox({ isMobile: true })

  expect(connectionSnapshot()).toEqual({
    label: 'Connected · 22:00',
    dotClassName: 'mobile-inbox-connection-dot',
  })
})

it('shows the last update time and error dot while the iPhone inbox is disconnected', () => {
  renderInbox({
    isMobile: true,
    error: 'The session feed disconnected.',
    connectionError: 'The session feed disconnected.',
  })

  expect(connectionSnapshot()).toEqual({
    label: 'Disconnected · Last updated 22:00',
    dotClassName: 'mobile-inbox-connection-dot is-disconnected',
  })
})

it('keeps a connected status when saved view storage fails', () => {
  renderInbox({
    isMobile: true,
    error: 'Unable to load saved inbox views.',
  })

  expect(connectionSnapshot()).toEqual({
    label: 'Connected · 22:00',
    dotClassName: 'mobile-inbox-connection-dot',
  })
})

it.each([
  ['desktop', false],
  ['phone', true],
] as const)(
  'closes the Done sessions from the folded %s Done row',
  (_layout, isMobile) => {
    const onCloseDone = vi.fn()
    renderInbox({ isMobile, doneExpanded: false, onCloseDone })

    act(() => {
      container
        .querySelector<HTMLButtonElement>(
          '.done-collapsed-row .inbox-close-all',
        )
        ?.click()
    })

    expect(onCloseDone.mock.calls).toEqual([
      [sessions.filter((s) => s.category === 'done')],
    ])
  },
)

it('closes all Done sessions even when filters hide them', () => {
  const onCloseDone = vi.fn()
  renderInbox({ filterQuery: 'project:missing', onCloseDone })

  act(() => {
    container
      .querySelector<HTMLButtonElement>('.done-collapsed-row .inbox-close-all')
      ?.click()
  })

  expect(onCloseDone.mock.calls).toEqual([
    [sessions.filter((s) => s.category === 'done')],
  ])
})

it('opens the filter dialog from its button', () => {
  renderInbox()

  act(() => {
    container
      .querySelector<HTMLButtonElement>('.inbox-filter-open')
      ?.dispatchEvent(new MouseEvent('click', { bubbles: true }))
  })

  expect(dialogSnapshot()).toEqual({ isOpen: true })
})

it('shows the iPhone filter as a full-screen dialog and applies its query', () => {
  const onFilterQueryChange = vi.fn()
  const onFilterDialogOpenChange = vi.fn()
  renderInbox({
    isMobile: true,
    filterQuery: 'project:web-app',
    filterDialogOpen: true,
    onFilterQueryChange,
    onFilterDialogOpenChange,
  })
  const dialog = container.querySelector('.inbox-filter-mobile-dialog')

  act(() => {
    container
      .querySelector<HTMLButtonElement>('.inbox-filter-mobile-footer button')
      ?.click()
  })

  const snapshot = () => ({
    presentation: container
      .querySelector('.mobile-sheet-overlay')
      ?.getAttribute('data-presentation'),
    dialogRole: dialog?.getAttribute('role'),
    appliedQuery: onFilterQueryChange.mock.calls,
    openChanges: onFilterDialogOpenChange.mock.calls,
  })
  expect(snapshot()).toEqual({
    presentation: 'fullscreen',
    dialogRole: 'dialog',
    appliedQuery: [['project:web-app']],
    openChanges: [[false]],
  })
})

it('keeps keyboard focus inside the iPhone filter dialog', () => {
  renderInbox({ isMobile: true })
  const openButton =
    container.querySelector<HTMLButtonElement>('.inbox-filter-open')
  const dialog = container.querySelector<HTMLElement>(
    '.inbox-filter-mobile-dialog',
  )
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Inbox filter query"]',
  )
  const lastButton = container.querySelector<HTMLButtonElement>(
    '.inbox-filter-mobile-footer button',
  )
  if (
    openButton === null ||
    dialog !== null ||
    input !== null ||
    lastButton !== null
  ) {
    throw new Error('Expected the iPhone filter to start closed')
  }

  act(() => {
    openButton.focus()
    openButton.click()
  })
  const activeDialog = container.querySelector<HTMLElement>(
    '.inbox-filter-mobile-dialog',
  )
  const activeInput = container.querySelector<HTMLInputElement>(
    '[aria-label="Inbox filter query"]',
  )
  if (activeDialog === null || activeInput === null) {
    throw new Error('Expected the iPhone filter controls')
  }
  const inputFocusedOnOpen = document.activeElement === activeInput
  act(() => {
    openButton.focus()
  })
  const focusReturnedInsideDialog = activeDialog.contains(
    document.activeElement,
  )
  act(() => {
    activeDialog.dispatchEvent(
      new KeyboardEvent('keydown', {
        key: 'Escape',
        bubbles: true,
        cancelable: true,
      }),
    )
  })

  const snapshot = () => ({
    inputFocusedOnOpen,
    focusReturnedInsideDialog,
    dialogClosed:
      container.querySelector('.inbox-filter-mobile-dialog') === null,
    focusRestored: document.activeElement === openButton,
  })
  expect(snapshot()).toEqual({
    inputFocusedOnOpen: true,
    focusReturnedInsideDialog: true,
    dialogClosed: true,
    focusRestored: true,
  })
})

it('opens the filter dialog with slash', () => {
  renderInbox()

  act(() => {
    window.dispatchEvent(
      new KeyboardEvent('keydown', {
        key: '/',
        bubbles: true,
        cancelable: true,
      }),
    )
  })

  expect(dialogSnapshot()).toEqual({ isOpen: true })
})

it('leaves slash unhandled when the filter query input has focus', () => {
  renderInbox()
  act(() => {
    window.dispatchEvent(
      new KeyboardEvent('keydown', {
        key: '/',
        bubbles: true,
        cancelable: true,
      }),
    )
  })
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Inbox filter query"]',
  )
  const slashEvent = new KeyboardEvent('keydown', {
    key: '/',
    bubbles: true,
    cancelable: true,
  })

  act(() => {
    input?.dispatchEvent(slashEvent)
  })

  expect(slashInputSnapshot(slashEvent)).toEqual({
    defaultPrevented: false,
    isOpen: true,
  })
})

it('closes the filter dialog with Escape', () => {
  renderInbox()
  act(() => {
    window.dispatchEvent(
      new KeyboardEvent('keydown', {
        key: '/',
        bubbles: true,
        cancelable: true,
      }),
    )
  })
  act(() => {
    container.querySelector('[aria-label="Inbox filter query"]')?.dispatchEvent(
      new KeyboardEvent('keydown', {
        key: 'Escape',
        bubbles: true,
        cancelable: true,
      }),
    )
  })

  expect(dialogSnapshot()).toEqual({ isOpen: false })
})

it.each([
  { name: 'while composing', init: { isComposing: true } },
  { name: 'that confirms a composition', init: { keyCode: 229 } },
])('keeps the filter dialog open on an Escape $name', ({ init }) => {
  renderInbox()
  act(() => {
    window.dispatchEvent(
      new KeyboardEvent('keydown', {
        key: '/',
        bubbles: true,
        cancelable: true,
      }),
    )
  })
  act(() => {
    container.querySelector('[aria-label="Inbox filter query"]')?.dispatchEvent(
      new KeyboardEvent('keydown', {
        key: 'Escape',
        bubbles: true,
        cancelable: true,
        ...init,
      }),
    )
  })

  expect(dialogSnapshot()).toEqual({ isOpen: true })
})

it('applies the query when the dialog form is submitted', () => {
  renderInbox()
  act(() => {
    container
      .querySelector<HTMLButtonElement>('.inbox-filter-open')
      ?.dispatchEvent(new MouseEvent('click', { bubbles: true }))
  })
  act(() => {
    submitFilterQuery('project:worker')
  })

  expect(appliedFilterSnapshot()).toEqual({
    dialogOpen: false,
    chips: 'Project worker×',
    headings: ['Others1'],
    visibleTitles: ['Inspect worker output'],
  })
})

it('removes only the filter chip that was cleared', () => {
  renderInbox()
  act(() => {
    container
      .querySelector<HTMLButtonElement>('.inbox-filter-open')
      ?.dispatchEvent(new MouseEvent('click', { bubbles: true }))
  })
  act(() => {
    submitFilterQuery('project:web-app kind:review')
  })
  act(() => {
    container
      .querySelector<HTMLButtonElement>('[aria-label="Remove Project filter"]')
      ?.dispatchEvent(new MouseEvent('click', { bubbles: true }))
  })

  expect(chipSnapshot()).toEqual({
    chips: 'Kind review×',
    visibleTitles: ['Review the changes'],
  })
})

it.each([
  { name: 'a bare number', filterQuery: 'task:73' },
  { name: 'a hash prefix', filterQuery: 'task:#73' },
  { name: 'the displayed form', filterQuery: 'task:TQ-73' },
])('labels a task filter typed with $name as tq-73', ({ filterQuery }) => {
  renderInbox({ filterQuery })

  expect(container.querySelector('.inbox-filter-chips')?.textContent).toBe(
    'tq task tq-73×',
  )
})

it('lists tq tasks as tq-N in the dialog and filters by the bare number', () => {
  const task = {
    id: 'sample-task',
    number: 73,
    title: 'Sample task',
    priority: null,
  }
  renderInbox({ sessions: sessions.map((session) => ({ ...session, task })) })
  act(() => {
    container.querySelector<HTMLButtonElement>('.inbox-filter-open')?.click()
  })
  act(() => {
    Array.from(
      container.querySelectorAll<HTMLButtonElement>('.inbox-filter-field'),
    )
      .find((button) => button.textContent.includes('tq task'))
      ?.click()
  })
  act(() => {
    clickFilterOption('tq-73')
  })

  const snapshot = () => ({
    options: Array.from(
      container.querySelectorAll('.inbox-filter-option-label'),
      (label) => label.textContent,
    ),
    query: container.querySelector<HTMLInputElement>(
      '[aria-label="Inbox filter query"]',
    )?.value,
  })
  expect(snapshot()).toEqual({ options: ['tq-73'], query: 'task:73' })
})

it('clears all active inbox filters from the mobile filter bar', () => {
  const onFilterQueryChange = vi.fn()
  renderInbox({
    isMobile: true,
    filterQuery: 'project:web-app kind:review',
    onFilterQueryChange,
  })

  act(() => {
    container.querySelector<HTMLButtonElement>('.inbox-filter-clear')?.click()
  })

  expect(onFilterQueryChange.mock.calls).toEqual([['']])
})

function swipeLeft(row: Element) {
  act(() => {
    for (const [type, x] of [
      ['pointerdown', 260],
      ['pointermove', 120],
      ['pointerup', 120],
    ] as const) {
      row.dispatchEvent(
        new PointerEvent(type, {
          bubbles: true,
          cancelable: true,
          pointerId: 1,
          pointerType: 'touch',
          clientX: x,
          clientY: 20,
        }),
      )
    }
  })
}

it('runs Close from the swipe action without opening the session', () => {
  const onSelect = vi.fn()
  const onCloseSession = vi.fn()
  renderInbox({ isMobile: true, onSelect, onCloseSession })
  const row = container.querySelector<HTMLButtonElement>(
    '.inbox-item-group [data-session-row]',
  )
  if (row === null) throw new Error('Expected the sample inbox row')

  swipeLeft(row)
  act(() => {
    container
      .querySelector<HTMLButtonElement>(
        '[aria-label="Close: Check the retry policy"]',
      )
      ?.click()
  })

  const snapshot = () => ({
    closeCalls: onCloseSession.mock.calls,
    selectCalls: onSelect.mock.calls,
  })
  expect(snapshot()).toEqual({
    closeCalls: [['sample-needs-action']],
    selectCalls: [],
  })
})

it.each([
  {
    name: 'an item row',
    selector: '.inbox-item-group [data-session-row]',
    title: 'Check the retry policy',
  },
  {
    name: 'a Later row',
    selector: '.later-session-list [data-session-row]',
    title: 'Review the changes',
  },
  {
    name: 'a Done row',
    selector: '.done-section [data-session-row]',
    title: 'Document request limits',
  },
])('reveals only Close on $name', ({ selector, title }) => {
  renderInbox({ isMobile: true, onCloseSession: () => undefined })
  const row = container.querySelector<HTMLButtonElement>(selector)
  if (row === null) throw new Error('Expected the sample row')

  swipeLeft(row)

  const item = row.closest('.session-list-item')
  const snapshot = () => ({
    isSwiped: item?.classList.contains('is-swiped'),
    transform: row.style.transform,
    actions: Array.from(
      item?.querySelectorAll('.inbox-row-swipe-actions button') ?? [],
      (button) => button.getAttribute('aria-label'),
    ),
  })
  expect(snapshot()).toEqual({
    isSwiped: true,
    transform: 'translateX(-88px)',
    actions: [`Close: ${title}`],
  })
})

it('keeps swipe actions visible when vertical scrolling starts on a swiped row', () => {
  const onSelect = vi.fn()
  renderInbox({
    isMobile: true,
    onCloseSession: () => undefined,
    onSelect,
  })
  const row = container.querySelector<HTMLButtonElement>(
    '.inbox-item-group [data-session-row]',
  )
  if (row === null) throw new Error('Expected the sample inbox row')
  const dispatchPointer = (type: string, x: number, y: number) =>
    row.dispatchEvent(
      new PointerEvent(type, {
        bubbles: true,
        cancelable: true,
        pointerId: 1,
        pointerType: 'touch',
        clientX: x,
        clientY: y,
      }),
    )

  act(() => {
    dispatchPointer('pointerdown', 260, 20)
    dispatchPointer('pointermove', 120, 20)
    dispatchPointer('pointerup', 120, 20)
  })
  act(() => {
    dispatchPointer('pointerdown', 260, 20)
    dispatchPointer('pointermove', 260, 40)
  })
  act(() => {
    dispatchPointer('pointerup', 260, 40)
    row.dispatchEvent(new MouseEvent('click', { bubbles: true }))
  })

  const item = row.closest('.session-list-item')
  const snapshot = () => ({
    isSwiped: item?.classList.contains('is-swiped'),
    transform: row.style.transform,
    actions: Array.from(
      item?.querySelectorAll('button[aria-label]') ?? [],
      (button) => button.getAttribute('aria-label'),
    ),
    selectCalls: onSelect.mock.calls,
  })
  expect(snapshot()).toEqual({
    isSwiped: true,
    transform: 'translateX(-88px)',
    actions: ['Close: Check the retry policy'],
    selectCalls: [],
  })
})

it('opens the mobile row actions sheet after a long press', () => {
  const onCloseSession = vi.fn()
  renderInbox({ isMobile: true, onCloseSession })
  const row = container.querySelector<HTMLButtonElement>(
    '.inbox-item-group [data-session-row]',
  )
  if (row === null) throw new Error('Expected the sample inbox row')
  vi.useFakeTimers()

  act(() => {
    row.dispatchEvent(
      new PointerEvent('pointerdown', {
        bubbles: true,
        cancelable: true,
        pointerId: 1,
        pointerType: 'touch',
        clientX: 100,
        clientY: 20,
      }),
    )
  })
  act(() => {
    vi.advanceTimersByTime(500)
  })

  const actionSheet = container.querySelector('[aria-label="Session actions"]')
  const actionSheetSnapshot = {
    open: actionSheet?.getAttribute('role'),
    focusInside: actionSheet?.contains(document.activeElement),
    actions: Array.from(
      actionSheet?.querySelectorAll('[role="menuitem"]') ?? [],
      (item) => item.textContent.trim(),
    ),
  }
  act(() => {
    actionSheet?.querySelector<HTMLButtonElement>('[role="menuitem"]')?.click()
  })
  const snapshot = () => ({
    actionSheetSnapshot,
    closeCalls: onCloseSession.mock.calls,
    sheetOpen:
      container.querySelector('[aria-label="Session actions"]') !== null,
  })
  expect(snapshot()).toEqual({
    actionSheetSnapshot: {
      open: 'dialog',
      focusInside: true,
      actions: ['Close session…'],
    },
    closeCalls: [['sample-needs-action']],
    sheetOpen: false,
  })
  vi.useRealTimers()
})

it('cancels a long press when another pointer touches the row', () => {
  renderInbox({ isMobile: true, onCloseSession: () => undefined })
  const row = container.querySelector<HTMLButtonElement>(
    '.inbox-item-group [data-session-row]',
  )
  if (row === null) throw new Error('Expected the sample inbox row')
  vi.useFakeTimers()

  act(() => {
    for (const pointerId of [1, 2]) {
      row.dispatchEvent(
        new PointerEvent('pointerdown', {
          bubbles: true,
          cancelable: true,
          pointerId,
          pointerType: 'touch',
          clientX: 100,
          clientY: 20,
        }),
      )
    }
    vi.advanceTimersByTime(500)
  })

  const snapshot = () => ({
    sheetOpen:
      container.querySelector('[aria-label="Session actions"]') !== null,
    transform: row.style.transform,
  })
  expect(snapshot()).toEqual({ sheetOpen: false, transform: 'translateX(0px)' })
})

it('shows the mobile Save view sheet and saves its entered name', () => {
  const onSaveView = vi.fn()
  renderInbox({
    isMobile: true,
    filterQuery: 'project:web-app kind:review',
    saveViewOpen: true,
    saveViewName: 'Service reviews',
    onSaveView,
  })
  const saveViewDialog = container.querySelector('[aria-label="Save view"]')

  act(() => {
    saveViewDialog
      ?.querySelector<HTMLButtonElement>('button[type="submit"]')
      ?.click()
  })

  const snapshot = () => ({
    role: saveViewDialog?.getAttribute('role'),
    summary: saveViewDialog?.querySelector('.inbox-save-view-summary')
      ?.textContent,
    saveCalls: onSaveView.mock.calls,
  })
  expect(snapshot()).toEqual({
    role: 'dialog',
    summary: 'Project web-app · Kind review',
    saveCalls: [['Service reviews']],
  })
})

it('toggles dialog options while retaining other filter fields', () => {
  renderInbox()
  act(() => {
    container
      .querySelector<HTMLButtonElement>('.inbox-filter-open')
      ?.dispatchEvent(new MouseEvent('click', { bubbles: true }))
  })
  act(() => {
    clickFilterOption('web-app')
  })
  act(() => {
    Array.from(
      container.querySelectorAll<HTMLButtonElement>('.inbox-filter-field'),
    )
      .find((button) => button.textContent.includes('Kind'))
      ?.click()
  })
  act(() => {
    clickFilterOption('Review')
  })
  act(() => {
    clickFilterOption('Review')
  })

  expect(checkboxSnapshot()).toEqual({
    query: 'project:web-app',
    reviewChecked: false,
    isOpen: true,
  })
})

it.each<{
  state: string
  run: () => Promise<AsyncActionOutcome>
  label: string
  failureMark: boolean
}>([
  {
    state: 'running',
    run: () => new Promise<AsyncActionOutcome>(() => undefined),
    label: 'Open navigation',
    failureMark: false,
  },
  {
    state: 'succeeded',
    run: () => Promise.resolve({ status: 'ranCommand' }),
    label: 'Open navigation',
    failureMark: false,
  },
  {
    state: 'failed',
    run: () =>
      Promise.resolve({
        status: 'commandFailed',
        exitCode: 1,
        error: 'The fixture action failed.',
      }),
    label: 'Open navigation, Activity has a failure',
    failureMark: true,
  },
])(
  'reflects a $state Activity action on phone navigation',
  async ({ run, label, failureMark }) => {
    function ActionHarness() {
      const startAsyncAction = useAsyncActionStarter(() => undefined)
      return (
        <>
          <button
            className="start-activity-action"
            type="button"
            onClick={() => {
              startAsyncAction({
                kind: 'command',
                sessionId: 'sample-progress',
                sessionTitle: 'Add request metrics',
                command: 'run fixture action',
                run,
              })
            }}
          >
            Start Activity action
          </button>
          <InboxHarness props={{ isMobile: true }} />
        </>
      )
    }

    root = createRoot(container)
    act(() => {
      root?.render(
        <AsyncActionFeedbackProvider>
          <ActionHarness />
        </AsyncActionFeedbackProvider>,
      )
    })
    await act(() => {
      container
        .querySelector<HTMLButtonElement>('.start-activity-action')
        ?.click()
      // Lets the action settle before act flushes.
      return Promise.resolve()
    })

    const button = container.querySelector('.mobile-nav-action')
    const snapshot = () => ({
      label: button?.getAttribute('aria-label'),
      failureMark: button?.querySelector('.mobile-nav-failure') !== null,
    })
    expect(snapshot()).toEqual({ label, failureMark })
  },
)
