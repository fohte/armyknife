import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import type { AgentUsage } from '#agent-usage'
import { App } from '#App'
import { formatMessageTime } from '#components/message-time'
import {
  emptyNewSessionDraftFields,
  encodeNewSessionDraft,
  NEW_SESSION_DRAFT_STORAGE_KEY,
} from '#new-session-draft'
import { readSavedInboxViews } from '#saved-inbox-views'
import { useSessionHistory } from '#session-history'
import type {
  Session,
  SessionsResponse,
  UntilDoneResult,
  UntilDoneTarget,
} from '#types'

const capturedFeed = vi.hoisted(() => ({
  startCount: 0,
  onSessions: null as
    | ((
        response: unknown,
        changedSessionIds: readonly string[],
        changedSessions: readonly Session[],
        removedSessionIds: readonly string[],
      ) => void)
    | null,
  onUpdateAvailable: null as ((version: string | null) => void) | null,
  onUsage: null as ((usage: AgentUsage) => void) | null,
  onUsageError: null as (() => void) | null,
}))

vi.mock('#components/use-session-work-type', async () => {
  const { createEmptySessionWorkType } =
    await import('#components/use-session-work-type-fixtures.test')
  return { useSessionWorkType: createEmptySessionWorkType }
})

vi.mock('#session-feed', async (importOriginal) => ({
  ...(await importOriginal<typeof import('#session-feed')>()),
  startSessionFeed: (
    onSessions: (
      response: unknown,
      changedSessionIds: readonly string[],
      changedSessions: readonly Session[],
      removedSessionIds: readonly string[],
    ) => void,
    _onError: (message: string | null) => void,
    dependencies?: {
      onUpdateAvailable?: (version: string | null) => void
      onUsage?: (usage: AgentUsage) => void
      onUsageError?: () => void
    },
  ) => {
    capturedFeed.startCount += 1
    capturedFeed.onSessions = onSessions
    capturedFeed.onUpdateAvailable = dependencies?.onUpdateAvailable ?? null
    capturedFeed.onUsage = dependencies?.onUsage ?? null
    capturedFeed.onUsageError = dependencies?.onUsageError ?? null
    return () => {
      capturedFeed.onSessions = null
      capturedFeed.onUpdateAvailable = null
      capturedFeed.onUsage = null
      capturedFeed.onUsageError = null
    }
  },
}))

let container: HTMLDivElement
let root: Root | null = null
let mobileViewportMatches = false
let wideViewportMatches = false
const nativeMatchMedia = window.matchMedia.bind(window)
const mediaQueries = new Set<MediaQueryList>()
const visibilityStateDescriptor = Object.getOwnPropertyDescriptor(
  document,
  'visibilityState',
)

function setVisibilityState(visibilityState: DocumentVisibilityState) {
  Object.defineProperty(document, 'visibilityState', {
    configurable: true,
    value: visibilityState,
  })
  document.dispatchEvent(new Event('visibilitychange'))
}

function matchMediaMock(media: string): MediaQueryList {
  const query = nativeMatchMedia(media)
  Object.defineProperty(query, 'matches', {
    configurable: true,
    get: () =>
      media === '(min-width: 1200px)'
        ? wideViewportMatches
        : mobileViewportMatches,
  })
  mediaQueries.add(query)
  return query
}

function setMobileViewport(matches: boolean) {
  mobileViewportMatches = matches
  for (const query of mediaQueries) {
    query.dispatchEvent(
      new MediaQueryListEvent('change', {
        matches,
        media: query.media,
      }),
    )
  }
}

function session(
  id: string,
  title: string,
  category: Session['category'] = 'needs_action',
  elapsedSeconds = 8,
  project = 'sample project',
  parent: Session['parent'] = null,
  ancestorSessionIds = parent === null ? [] : [parent.id],
  workType: string | null = null,
): Session {
  return {
    id,
    workType,
    category,
    isPaused: false,
    kind: category === 'needs_action' ? 'Question' : null,
    title,
    preview: null,
    elapsedSeconds,
    unread: false,
    task: null,
    repo: 'example/service',
    project,
    parent,
    ancestorSessionIds,
    pullRequest: null,
    // Items that wait since the same time keep the order of their sessions.
    ...(category === 'needs_action'
      ? {
          waitingItems: [
            { kind: 'Question', since: '2020-01-01T00:00:00.000Z' },
          ],
        }
      : {}),
  }
}

// Left out of the Inbox list by its category, while it still waits.
function waitingSession(
  id: string,
  title: string,
  category: Session['category'],
): Session {
  return { ...session(id, title), category, kind: null }
}

function untilDoneResult(
  outcome: UntilDoneResult['outcome'],
  occurredAt: string,
): UntilDoneResult {
  const targetReference =
    'https://github.com/example-org/example-service/pull/42'
  return {
    outcome,
    taskId: 'example-task',
    targets: [
      {
        id: targetReference,
        kind: 'github_pull_request',
        reference: targetReference,
        title: 'Example pull request',
        url: targetReference,
        state: outcome === 'resumed' ? 'resolved' : 'failed',
      },
    ],
    occurredAt,
    ...(outcome === 'failed'
      ? { reason: 'The example request was closed without merging.' }
      : {}),
  }
}

function SessionHistoryProbe() {
  const history = useSessionHistory()
  return (
    <>
      <output
        data-history-state={JSON.stringify({
          selectedId: history.selectedId,
          messageId: history.messageId,
          conversationOpen: history.conversationOpen,
        })}
      />
      <button
        data-serialize-link="true"
        onClick={() => {
          history.navigate((current) => current, 'replace')
        }}
        type="button"
      >
        Serialize linked message
      </button>
      <button
        data-switch-session="true"
        onClick={() => {
          history.navigate(
            (current) => ({ ...current, selectedId: 'fixture-next-session' }),
            'replace',
          )
        }}
        type="button"
      >
        Switch session
      </button>
    </>
  )
}

function renderSessionHistoryProbe() {
  const appRoot = createRoot(container)
  root = appRoot
  act(() => {
    appRoot.render(<SessionHistoryProbe />)
  })
}

function projectSessions(): Session[] {
  const sessions = [
    session(
      'session-guide-old',
      'Review the release notes',
      'in_progress',
      30,
      'sample project',
      null,
      [],
      'release-guide',
    ),
    session(
      'session-worker',
      'Handle an alert',
      'needs_action',
      8,
      'sample project',
      {
        id: 'session-parent',
        title: 'Session parent',
      },
      ['session-guide-old', 'session-parent'],
    ),
    session(
      'session-guide-new',
      'Prepare a launch checklist',
      'needs_action',
      8,
      'sample project',
      null,
      [],
      'release-guide',
    ),
  ]
  return sessions.map((entry) =>
    entry.workType === 'release-guide'
      ? { ...entry, workTypeNavLabel: 'Guides' }
      : entry,
  )
}

const openSessionCases = [
  {
    target: 'navigation row',
    selector:
      '.repository-nav .nav-row-button:has([title="Prepare a launch checklist"])',
    expectedTitle: 'Prepare a launch checklist',
    activation: 'click',
  },
  {
    target: 'navigation row',
    selector:
      '.repository-nav .nav-row-button:has([title="Prepare a launch checklist"])',
    expectedTitle: 'Prepare a launch checklist',
    activation: 'keyboard',
  },
] as const

it('reads and serializes the linked message URL parameter', () => {
  window.history.replaceState(
    null,
    '',
    '/?session=fixture-session&message=fixture-message',
  )
  renderSessionHistoryProbe()
  const parsedState = container
    .querySelector('output')
    ?.getAttribute('data-history-state')
  const serializeButton = container.querySelector<HTMLButtonElement>(
    '[data-serialize-link="true"]',
  )
  act(() => {
    serializeButton?.click()
  })

  const snapshot = () => ({
    parsedState,
    serializedUrl: window.location.search,
  })

  expect(snapshot()).toEqual({
    parsedState:
      '{"selectedId":"fixture-session","messageId":"fixture-message","conversationOpen":true}',
    serializedUrl:
      '?session=fixture-session&message=fixture-message&screen=conversation',
  })
})

it('clears the linked message when the selected session changes', () => {
  window.history.replaceState(
    null,
    '',
    '/?session=fixture-session&message=fixture-message',
  )
  renderSessionHistoryProbe()
  const switchButton = container.querySelector<HTMLButtonElement>(
    '[data-switch-session="true"]',
  )
  act(() => {
    switchButton?.click()
  })

  const snapshot = () => ({
    state: container
      .querySelector('output')
      ?.getAttribute('data-history-state'),
    url: window.location.search,
  })

  expect(snapshot()).toEqual({
    state:
      '{"selectedId":"fixture-next-session","messageId":null,"conversationOpen":true}',
    url: '?session=fixture-next-session&screen=conversation',
  })
})

it('keeps the session feed attached while recording an until-done result', () => {
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      {
        ...session('session-a', 'Review the example rollout', 'later'),
        untilDoneResult: untilDoneResult(
          'resumed',
          new Date(Date.now() - 60_000).toISOString(),
        ),
      },
    ],
  })

  expect(capturedFeed.startCount).toBe(1)
})

it('keeps a stale result in Activity when the iPhone opens with a hidden tab', () => {
  setMobileViewport(true)
  setVisibilityState('hidden')
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      {
        ...session('session-a', 'Review the example rollout', 'needs_action'),
        untilDoneResult: untilDoneResult(
          'failed',
          new Date(Date.now() - 60_000).toISOString(),
        ),
        untilDoneNeedsAction: true,
      },
    ],
  })
  clickButton('button[aria-label^="Activity,"]')

  const activityItem = container.querySelector(
    '.async-action-activity-list .async-action-item',
  )
  const actual = `${String(container.querySelectorAll('.async-action-toast-stack .async-action-item').length)}\n${activityItem?.querySelector('strong')?.textContent ?? ''}\n${activityItem?.querySelector('.async-action-session-link')?.textContent ?? ''}`
  expect(actual).toBe('0\nWait failed · PR #42\nReview the example rollout')
})

it('keeps ended sessions out of the navigation', () => {
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      {
        ...session(
          'ended-session',
          'Ended session',
          'needs_action',
          8,
          'ended project',
          null,
          [],
          'ended-work-type',
        ),
        isEnded: true,
      },
    ],
  })

  expect(
    Array.from(
      container.querySelectorAll('.repository-nav .nav-row-title'),
      (title) => title.textContent,
    ),
  ).toEqual([])
})

it('ignores shifted B', () => {
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-a', 'Sample session')],
  })
  const urlBefore = window.location.href

  let event: KeyboardEvent | undefined
  act(() => {
    event = dispatchKey(window, 'B', { shiftKey: true })
  })

  const snapshot = () => ({
    view: readActiveView(),
    url: window.location.href,
    defaultPrevented: event?.defaultPrevented,
  })
  expect(snapshot()).toEqual({
    view: 'Inbox',
    url: urlBefore,
    defaultPrevented: false,
  })
})

it.each(openSessionCases)(
  'opens $target without the Inbox list with $activation activation',
  async ({ selector, expectedTitle, activation }) => {
    renderApp()
    publishSessions({
      revision: 1,
      sessions: projectSessions(),
    })

    const target = container.querySelector<HTMLButtonElement>(selector)
    if (activation === 'click') {
      act(() => {
        target?.click()
      })
    } else {
      target?.focus()
      await act(async () => {
        await userEvent.keyboard('{Enter}')
      })
    }

    const snapshot = () => ({
      activeView: readActiveView(),
      inboxList: container.querySelector('.inbox-view') !== null,
      title: readConversationTitle(),
    })

    expect(snapshot()).toEqual({
      activeView: '',
      inboxList: false,
      title: expectedTitle,
    })
  },
)

function readDesktopScreen() {
  return {
    activeView: readActiveView(),
    inboxList: container.querySelector('.inbox-view') !== null,
    conversationTitle: readConversationTitle(),
    shadedRows: Array.from(
      container.querySelectorAll('.nav-session-row.is-open .nav-row-title'),
      (title) => title.textContent,
    ),
  }
}

it('keeps the reply draft while moving between a full-width conversation and the Inbox', async () => {
  mockComposerActions(true)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-a', 'First session')],
  })
  await waitForComposerActions()
  const reply = container.querySelector<HTMLTextAreaElement>(
    '.conversation-composer textarea',
  )
  if (reply === null) throw new Error('Reply field was not rendered')
  await act(async () => {
    await userEvent.fill(reply, 'Retry the sample job')
  })

  clickButton('.repository-nav .nav-row-button:has([title="First session"])')
  const fullWidth = readDesktopScreen()
  clickButton('.view-switch-button')

  const snapshot = () => ({
    fullWidth,
    inbox: readDesktopScreen(),
    draft: container.querySelector<HTMLTextAreaElement>(
      '.inbox-item-pane .conversation-composer textarea',
    )?.value,
  })
  expect(snapshot()).toEqual({
    fullWidth: {
      activeView: '',
      inboxList: false,
      conversationTitle: 'First session',
      shadedRows: ['First session'],
    },
    inbox: {
      activeView: 'Inbox',
      inboxList: true,
      conversationTitle: null,
      shadedRows: [],
    },
    draft: 'Retry the sample job',
  })
})

it('ignores j and k while the conversation takes the full width', () => {
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-a', 'First session'),
      session('session-b', 'Second session'),
    ],
  })
  clickButton('.repository-nav .nav-row-button:has([title="First session"])')

  const events: KeyboardEvent[] = []
  act(() => {
    events.push(dispatchKey(window, 'j'))
    events.push(dispatchKey(window, 'k'))
  })

  const snapshot = () => ({
    prevented: events.map((event) => event.defaultPrevented),
    title: readConversationTitle(),
    url: window.location.search,
  })
  expect(snapshot()).toEqual({
    prevented: [false, false],
    title: 'First session',
    url: '?session=session-a&screen=conversation',
  })
})

it('scrolls the selected row into view when the hidden Inbox list comes back', () => {
  const scrollIntoView = vi.spyOn(HTMLElement.prototype, 'scrollIntoView')
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-a', 'First session'),
      session('session-b', 'Second session'),
    ],
  })
  clickButton('.repository-nav .nav-row-button:has([title="Second session"])')
  scrollIntoView.mockClear()

  clickButton('.view-switch-button')

  const snapshot = () => ({
    selectedTitle: readSelectedTitle(),
    scrollOptions: scrollIntoView.mock.calls.map(([options]) => options),
  })
  expect(snapshot()).toEqual({
    selectedTitle: 'Second session',
    scrollOptions: [{ block: 'nearest' }],
  })
})

it('ignores session shortcuts on the new-session screen', async () => {
  vi.stubGlobal('fetch', createSessionLaunchFetcher(mockPendingResponse()))
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-a', 'First session'),
      session('session-b', 'Second session'),
    ],
  })
  clickButton('[aria-label="New session"]')
  await waitForDirectoryResults()
  const form = readDesktopScreen()

  const events: KeyboardEvent[] = []
  act(() => {
    events.push(dispatchKey(window, 'j'))
    events.push(dispatchKey(window, 'k'))
    events.push(dispatchKey(window, 'l'))
    events.push(dispatchKey(window, 'e'))
    events.push(dispatchKey(window, '.', { metaKey: true }))
  })

  const snapshot = () => ({
    form,
    prevented: events.map((event) => event.defaultPrevented),
  })
  expect(snapshot()).toEqual({
    form: {
      activeView: '',
      inboxList: false,
      conversationTitle: null,
      shadedRows: [],
    },
    prevented: [false, false, false, false, false],
  })
})

it('returns to the Inbox list from the new-session screen', async () => {
  vi.stubGlobal('fetch', createSessionLaunchFetcher(mockPendingResponse()))
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-a', 'First session')],
  })
  clickButton('[aria-label="New session"]')
  await waitForDirectoryResults()

  clickButton('.view-switch-button')

  const snapshot = () => ({
    form: container.querySelector('.new-session-view') !== null,
    screen: readDesktopScreen(),
    item: readItemTitle(),
  })
  expect(snapshot()).toEqual({
    form: false,
    screen: {
      activeView: 'Inbox',
      inboxList: true,
      conversationTitle: null,
      shadedRows: [],
    },
    item: 'First session',
  })
})

it('opens the session info and the Later menu over a full-width conversation', async () => {
  vi.stubGlobal('fetch', vi.fn<typeof fetch>(mockSessionActionFetch))
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-a', 'First session')],
  })
  clickButton('.repository-nav .nav-row-button:has([title="First session"])')

  const events: KeyboardEvent[] = []
  await act(async () => {
    events.push(dispatchKey(window, '.', { metaKey: true }))
    events.push(dispatchKey(window, 'l'))
    await flushAsyncState()
  })

  const snapshot = () => ({
    prevented: events.map((event) => event.defaultPrevented),
    sessionInfo: container.querySelector('.session-info') !== null,
    laterMenu: document.querySelector('.later-menu') !== null,
  })
  expect(snapshot()).toEqual({
    prevented: [true, true],
    sessionInfo: true,
    laterMenu: true,
  })
})

it.each([
  {
    where: 'a full-width conversation',
    showList: false,
    shown: 'First session',
  },
  {
    where: 'the Inbox list',
    showList: true,
    shown: 'Worker project session',
  },
])(
  'lets E close only the session shown on $where, with the Inbox filtered to another project',
  async ({ showList, shown }) => {
    renderApp()
    publishSessions({
      revision: 1,
      sessions: [
        session('session-a', 'First session'),
        session(
          'session-b',
          'Worker project session',
          'needs_action',
          8,
          'worker',
        ),
      ],
    })
    clickButton('.inbox-filter-open')
    const filterInput = container.querySelector<HTMLInputElement>(
      '[aria-label="Inbox filter query"]',
    )
    if (filterInput === null) throw new Error('Expected the Inbox filter input')
    await act(async () => {
      await userEvent.fill(filterInput, 'project:worker')
      await userEvent.keyboard('{Enter}')
    })
    clickButton('.repository-nav .nav-row-button:has([title="First session"])')
    if (showList) clickButton('.view-switch-button')

    const events: KeyboardEvent[] = []
    act(() => {
      events.push(dispatchKey(window, 'e'))
    })

    const snapshot = () => ({
      title: readConversationTitle() ?? readItemTitle(),
      prevented: events.map((event) => event.defaultPrevented),
      confirming: document.querySelector(
        '.session-close-confirmation-session strong',
      )?.textContent,
    })
    expect(snapshot()).toEqual({
      title: shown,
      prevented: [true],
      confirming: shown,
    })
  },
)

it('returns to the Inbox list when the full-width session leaves the list', () => {
  window.history.replaceState(
    null,
    '',
    '/?session=session-a&screen=conversation',
  )
  renderApp()
  const whileLoading = container.querySelector('.inbox-view') !== null
  publishSessions({
    revision: 1,
    sessions: [
      session('session-a', 'First session'),
      session('session-b', 'Second session'),
    ],
  })
  const loaded = readDesktopScreen()

  publishSessions({
    revision: 2,
    sessions: [session('session-b', 'Second session')],
  })

  const snapshot = () => ({
    whileLoading,
    loaded,
    closed: readDesktopScreen(),
    item: readItemTitle(),
  })
  expect(snapshot()).toEqual({
    whileLoading: false,
    loaded: {
      activeView: '',
      inboxList: false,
      conversationTitle: 'First session',
      shadedRows: ['First session'],
    },
    closed: {
      activeView: 'Inbox',
      inboxList: true,
      conversationTitle: null,
      shadedRows: [],
    },
    item: 'Second session',
  })
})

it('shows configured work-type sessions within the needs-action group', () => {
  setPlatform('MacIntel')
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      {
        ...session(
          'session-pm',
          'Coordinate a project',
          'needs_action',
          8,
          'sample project',
          null,
          [],
          'project-management',
        ),
        workTypeNavLabel: 'PM',
      },
    ],
  })
  act(() => {
    dispatchKey(window, 'k', { metaKey: true })
  })

  const groups = Array.from(
    container.querySelectorAll('.command-palette-group'),
  )
  const needsActionGroup = groups.find(
    (group) => group.querySelector('h2')?.textContent === 'NEEDS ACTION',
  )
  const snapshot = () => ({
    headings: groups.map((group) => group.querySelector('h2')?.textContent),
    sessionTitle: needsActionGroup?.querySelector(
      '.command-palette-item .session-title',
    )?.textContent,
  })

  expect(snapshot()).toEqual({
    headings: ['NEEDS ACTION', 'COMMANDS'],
    sessionTitle: 'Coordinate a project',
  })
})

it('opens a Later session from Nav while Later is collapsed', () => {
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-later-guide', 'Defer a report', 'later')],
  })

  act(() => {
    container
      .querySelector<HTMLButtonElement>(
        '.repository-nav .nav-row-button:has([title="Defer a report"])',
      )
      ?.click()
  })

  expect(readConversationTitle()).toBe('Defer a report')
})

function sessionWithPullRequest(
  category: Session['category'],
  readyToMergeSince: string | null = '2020-01-01T00:00:00.000Z',
): Session {
  return {
    ...session('session-merge', 'Wait for the merge', category),
    waitingItems: [],
    untilDone: { waiting: category === 'later', targets: [] },
    pullRequests: [
      {
        number: 12,
        state: 'Open',
        owner: 'example',
        repo: 'service',
        title: 'Limit the retries',
        ...(readyToMergeSince === null ? {} : { readyToMergeSince }),
      },
    ],
  }
}

function clickRow(title: string) {
  act(() => {
    Array.from(
      container.querySelectorAll<HTMLButtonElement>('[data-session-row]'),
    )
      .find((row) => row.textContent.includes(title))
      ?.click()
  })
}

const question = session('session-question', 'Reply to the question')

it.each<{
  name: string
  before: Session
  act: () => void
  after: Session
  expected: string[]
}>([
  {
    name: 'keeps Later folded after a picked Merge row goes away',
    before: sessionWithPullRequest('later'),
    act: () => {
      clickRow('PR #12')
    },
    after: sessionWithPullRequest('later', null),
    expected: ['Reply to the question'],
  },
  {
    name: 'unfolds Later when a session with a Merge row is opened from Nav',
    before: sessionWithPullRequest('later'),
    act: () => {
      clickButton(
        '.repository-nav .nav-row-button:has([title="Wait for the merge"])',
      )
      // A desktop shows the conversation without the Inbox list.
      clickButton('.view-switch-button')
    },
    after: sessionWithPullRequest('later'),
    expected: [
      'Reply to the question',
      'PR #12 Limit the retries',
      'Wait for the merge',
    ],
  },
  {
    name: 'unfolds Later when the session of a picked Merge row moves to Later',
    before: sessionWithPullRequest('done'),
    act: () => {
      clickRow('PR #12')
    },
    after: sessionWithPullRequest('later'),
    expected: [
      'Reply to the question',
      'PR #12 Limit the retries',
      'Wait for the merge',
    ],
  },
])('$name', ({ before, act: select, after, expected }) => {
  renderApp()
  publishSessions({ revision: 1, sessions: [question, before] })
  select()
  publishSessions({ revision: 2, sessions: [question, after] })

  expect(readSessionTitles()).toEqual(expected)
})

it('unfolds Later when the URL opens a session with a Merge row', () => {
  window.history.replaceState(null, '', '/?session=session-merge')
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [sessionWithPullRequest('later')],
  })

  expect(readSessionTitles()).toEqual([
    'PR #12 Limit the retries',
    'Wait for the merge',
  ])
})

it('keeps Later folded when the app selects a Merge row by itself', () => {
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [sessionWithPullRequest('later')],
  })

  expect(readSessionTitles()).toEqual(['PR #12 Limit the retries'])
})

const laterPresetTimes = {
  one_hour: { when: '16:00', deadline: '2030-03-04T16:00:00Z' },
  this_evening: { when: '19:00', deadline: '2030-03-04T19:00:00Z' },
  tomorrow: { when: 'Tue 9:00', deadline: '2030-03-05T09:00:00Z' },
  next_week: { when: 'Mon 3/11', deadline: '2030-03-11T09:00:00Z' },
  until_it_changes: { when: 'next activity', deadline: null },
}

function requestUrl(input: RequestInfo | URL) {
  if (typeof input === 'string') {
    return input
  }
  return input instanceof URL ? input.href : input.url
}

function jsonResponse(body: unknown, status = 200) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  })
}

function mockJsonResponse(body: unknown, status = 200) {
  const response = new Response(null, {
    status,
    headers: { 'Content-Type': 'application/json' },
  })
  // Keep mocked body reads in the microtask queue instead of Chromium's networking task queue.
  Object.defineProperties(response, {
    json: { value: () => Promise.resolve(body) },
    text: { value: () => Promise.resolve(JSON.stringify(body)) },
  })
  return response
}

const exampleLaunchDirectory = {
  path: '/Users/example/work/service',
  source: 'recent' as const,
}

function createSessionLaunchFetcher(
  launchResponse: Response | Promise<Response>,
) {
  return vi.fn<typeof fetch>((input, init) => {
    const url = requestUrl(input)
    if (url === '/api/directories') {
      return Promise.resolve(
        jsonResponse({ directories: [exampleLaunchDirectory] }),
      )
    }
    if (url === '/api/sessions' && init?.method === 'POST') {
      return Promise.resolve(launchResponse)
    }
    return mockPendingResponse()
  })
}

async function waitForDirectoryResults() {
  await vi.waitFor(async () => {
    await act(async () => {
      await new Promise<void>((resolve) => window.setTimeout(resolve, 0))
    })
    expect(container.querySelector('.session-directory-option')).not.toBeNull()
  })
}

async function clickButtonAndFlush(selector: string) {
  const button = container.querySelector<HTMLButtonElement>(selector)
  if (button === null) throw new Error(`Button not found: ${selector}`)
  await act(async () => {
    button.click()
    await new Promise<void>((resolve) => window.setTimeout(resolve, 0))
  })
}

async function startNewSessionFromForm() {
  clickButton('[aria-label="New session"]')
  await waitForDirectoryResults()
  clickButton('[aria-label="Select directory /Users/example/work/service"]')
  await clickButtonAndFlush('[aria-label="Start session"]')
}

function pressEscapeInNewSessionInput() {
  const input = container.querySelector<HTMLElement>(
    '.new-session-view input[role="combobox"], .new-session-view textarea',
  )
  if (input === null) throw new Error('New session input was not rendered')
  input.focus()
  dispatchKey(input, 'Escape')
}

function requestPath(input: RequestInfo | URL) {
  return new URL(requestUrl(input), 'http://localhost').pathname
}

function isConversationPaneRequest(input: RequestInfo | URL) {
  const path = new URL(requestUrl(input), 'http://localhost').pathname
  return path.endsWith('/messages') || path.endsWith('/actions')
}

function mockPendingResponse() {
  return new Promise<Response>(() => undefined)
}

function mockSessionActionFetch(input: RequestInfo | URL) {
  const response =
    requestUrl(input) === '/api/sessions/later-options'
      ? new Response(JSON.stringify(laterPresetTimes), { status: 200 })
      : new Response(null, { status: 204 })
  return isConversationPaneRequest(input)
    ? mockPendingResponse()
    : Promise.resolve(response)
}

function mockComposerActions(message: boolean) {
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>((input) => {
      if (requestUrl(input).endsWith('/actions')) {
        return Promise.resolve(
          jsonResponse({
            message,
            answerQuestion: true,
            interrupt: true,
            openInTerminal: true,
            rewind: false,
          }),
        )
      }
      return mockPendingResponse()
    }),
  )
}

function mockComposerActionsFailure() {
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>((input) => {
      if (requestUrl(input).endsWith('/actions')) {
        return Promise.resolve(jsonResponse({}, 500))
      }
      return mockPendingResponse()
    }),
  )
}

async function waitForComposerActions() {
  await act(async () => {
    for (
      let index = 0;
      index < 12 &&
      container
        .querySelector<HTMLFormElement>('.conversation-composer')
        ?.getAttribute('data-actions-settled') !== 'true';
      index += 1
    ) {
      await Promise.resolve()
    }
  })
}

function flushAsyncState() {
  return new Promise<void>((resolve) => window.setTimeout(resolve, 0))
}

async function flushAppUpdates() {
  await act(async () => {
    await flushAsyncState()
  })
}

function changeHistory(direction: 'back' | 'forward') {
  const popState = waitForPopState()
  window.history[direction]()
  return popState
}

function waitForPopState() {
  return new Promise<void>((resolve) => {
    window.addEventListener(
      'popstate',
      () => {
        resolve()
      },
      { once: true },
    )
  })
}
// The title of an item row, or of the session row of Later and Done.
function readSelectedTitle() {
  return (
    container.querySelector<HTMLElement>(
      '[data-session-row][aria-current="true"] :is(.inbox-item-title, .session-title)',
    )?.textContent ?? null
  )
}

function readConversationTitle() {
  return container.querySelector('.conversation-pane h1')?.textContent ?? null
}

function readItemTitle() {
  return container.querySelector('.inbox-item-pane h2')?.textContent ?? null
}

// A URL selects the session, and the conversation of a Later one stands beside
// the Inbox list.
function selectFromUrl(id: string) {
  window.history.replaceState(null, '', `/?session=${id}`)
}

function readSessionTitles() {
  return Array.from(
    container.querySelectorAll<HTMLElement>(
      '[data-session-row] :is(.inbox-item-title, .session-title)',
    ),
    (element) => element.textContent,
  )
}

function applyInboxFilter(query: string) {
  act(() => {
    container.querySelector<HTMLButtonElement>('.inbox-filter-open')?.click()
  })
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Inbox filter query"]',
  )
  act(() => {
    const valueSetter = Reflect.getOwnPropertyDescriptor(
      HTMLInputElement.prototype,
      'value',
    )?.set
    if (input !== null && valueSetter !== undefined) {
      Reflect.apply(valueSetter, input, [query])
      input.dispatchEvent(new Event('input', { bubbles: true }))
      container
        .querySelector('form.inbox-filter-search-row')
        ?.dispatchEvent(
          new Event('submit', { bubbles: true, cancelable: true }),
        )
    }
  })
}

it('moves through the items of the sessions with j, k, and a click', () => {
  const todo = (title: string, hour: string) => ({
    kind: 'Todo',
    title,
    since: `2020-01-01T${hour}:00:00.000Z`,
  })
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      {
        ...session('session-a', 'First session'),
        waitingItems: [
          todo('Read the release note', '10'),
          todo('Check the staging page', '12'),
        ],
      },
      {
        ...session('session-b', 'Second session'),
        waitingItems: [todo('Rename the worker', '11')],
      },
    ],
  })

  const selected = () => ({
    items: Array.from(
      container.querySelectorAll('[aria-current="true"] .inbox-item-title'),
      (element) => element.textContent,
    ),
    item: readItemTitle(),
  })
  const press = (key: string) => {
    act(() => {
      dispatchKey(window, key)
    })
    return selected()
  }
  const click = (index: number) => {
    act(() => {
      container
        .querySelectorAll<HTMLButtonElement>('[data-session-row]')
        .item(index)
        .click()
    })
    return selected()
  }
  const sequence = () => [
    selected(),
    press('j'),
    press('j'),
    press('j'),
    press('k'),
    click(2),
    click(0),
  ]

  const staging = {
    items: ['Check the staging page'],
    item: 'Check the staging page',
  }
  const worker = { items: ['Rename the worker'], item: 'Rename the worker' }
  const releaseNote = {
    items: ['Read the release note'],
    item: 'Read the release note',
  }
  expect(sequence()).toEqual([
    staging,
    worker,
    releaseNote,
    releaseNote,
    worker,
    releaseNote,
    staging,
  ])
})

it('selects the remaining item of the session when the selected one is answered', () => {
  const todo = (title: string, hour: string) => ({
    kind: 'Todo',
    title,
    since: `2020-01-01T${hour}:00:00.000Z`,
  })
  const releaseNote = todo('Read the release note', '10')
  const publish = (revision: number, waitingItems: (typeof releaseNote)[]) => {
    publishSessions({
      revision,
      sessions: [{ ...session('session-a', 'First session'), waitingItems }],
    })
  }
  renderApp()
  publish(1, [releaseNote, todo('Check the staging page', '12')])
  act(() => {
    container
      .querySelectorAll<HTMLButtonElement>('[data-session-row]')
      .item(1)
      .click()
  })

  publish(2, [releaseNote])

  const snapshot = () => ({
    selected: readSelectedTitle(),
    item: readItemTitle(),
  })
  expect(snapshot()).toEqual({
    selected: 'Read the release note',
    item: 'Read the release note',
  })
})

it('counts every item in the header and the navigation while a filter is on', () => {
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      {
        ...session('session-a', 'First session'),
        waitingItems: [
          { kind: 'Todo', since: '2020-01-01T10:00:00.000Z' },
          { kind: 'Question', since: '2020-01-01T11:00:00.000Z' },
        ],
      },
      session('session-b', 'Second session', 'needs_action', 8, 'other'),
      {
        ...session('session-c', 'Third session'),
        waitingItems: [{ kind: 'Stopped', since: '2020-01-01T10:00:00.000Z' }],
      },
    ],
  })
  applyInboxFilter('project:other')

  const snapshot = () => ({
    header: container.querySelector('.inbox-title-count')?.textContent,
    navigation: container.querySelector('.view-switch-count')?.textContent,
    listed: readSessionTitles(),
  })
  expect(snapshot()).toEqual({
    header: '3',
    navigation: '3',
    listed: ['Second session'],
  })
})

it('selects nothing when the Inbox has no listed row', () => {
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-work', 'Update the client', 'in_progress'),
      session('session-waiting', 'Wait for the build', 'waiting'),
      session('session-done', 'Document the change', 'done'),
    ],
  })

  const snapshot = () => ({
    listed: readSessionTitles(),
    conversation: readConversationTitle(),
  })
  expect(snapshot()).toEqual({ listed: [], conversation: null })
})

it.each(['in_progress', 'waiting'] as const)(
  'keeps the item on screen when its session turns %s and leaves the list',
  (category) => {
    renderApp()
    publishSessions({
      revision: 1,
      sessions: [
        session('session-a', 'First session'),
        session('session-b', 'Second session'),
      ],
    })
    act(() => {
      dispatchKey(window, 'j')
    })
    publishSessions({
      revision: 2,
      sessions: [
        session('session-a', 'First session'),
        waitingSession('session-b', 'Second session', category),
      ],
    })
    const listed = readSessionTitles()
    const afterUpdate = readItemTitle()
    act(() => {
      dispatchKey(window, 'k')
    })

    const snapshot = () => ({
      listed,
      afterUpdate,
      afterMove: readItemTitle(),
    })
    expect(snapshot()).toEqual({
      listed: ['First session'],
      afterUpdate: 'Second session',
      afterMove: 'First session',
    })
  },
)

it.each(['j', 'k'])(
  'keeps the item on screen on %s when the Inbox has no listed row',
  (key) => {
    renderApp()
    publishSessions({
      revision: 1,
      sessions: [session('session-a', 'First session')],
    })
    publishSessions({
      revision: 2,
      sessions: [waitingSession('session-a', 'First session', 'in_progress')],
    })
    act(() => {
      dispatchKey(window, key)
    })

    const snapshot = () => ({
      listed: readSessionTitles(),
      item: readItemTitle(),
    })
    expect(snapshot()).toEqual({ listed: [], item: 'First session' })
  },
)

it.each([
  ['desktop', renderApp],
  ['mobile', renderMobileApp],
])('keeps ended sessions out of the %s Inbox', (_device, render) => {
  render()
  publishSessions({
    revision: 1,
    sessions: [
      {
        ...session('ended-session', 'Ended session'),
        isEnded: true,
      },
    ],
  })

  expect(
    Array.from(
      container.querySelectorAll('.inbox-view [data-session-row]'),
      (row) => row.textContent,
    ),
  ).toEqual([])
})

it('lists an ended starred session in the navigation only while it is open', () => {
  window.history.replaceState(null, '', '/?session=ended-session')
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      {
        ...session('ended-session', 'Ended session'),
        isEnded: true,
        isToday: true,
      },
    ],
  })

  const titles = () =>
    Array.from(
      container.querySelectorAll('.agent-watch-nav .nav-row-title'),
      (title) => title.textContent,
    )

  const whileOpen = titles()
  clickButton('.view-switch-button')

  const snapshot = () => ({ whileOpen, afterLeaving: titles() })
  expect(snapshot()).toEqual({
    whileOpen: ['Ended session', 'service', 'Ended session'],
    afterLeaving: [],
  })
})

it('shades the navigation row on a phone only while the conversation is on screen', () => {
  renderMobileApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-a', 'First session')],
  })
  const shaded = () =>
    Array.from(
      container.querySelectorAll('.nav-session-row.is-open .nav-row-title'),
      (title) => title.textContent,
    )
  clickButton('[aria-label="Open navigation"]')
  const fromInbox = shaded()

  clickButton('.repository-nav .nav-row-button:has([title="First session"])')
  clickButton('[aria-label="Open navigation"]')

  const snapshot = () => ({ fromInbox, fromConversation: shaded() })
  expect(snapshot()).toEqual({
    fromInbox: [],
    fromConversation: ['First session'],
  })
})

function readSavedViewNames() {
  return Array.from(
    container.querySelectorAll('.inbox-filter-view-name'),
    (element) => element.textContent,
  )
}

function readActiveView() {
  const inbox = container.querySelector(
    '.view-switch-button[aria-pressed="true"]',
  )
  return inbox === null ? '' : 'Inbox'
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null
}

function readStoredNewSessionDraft() {
  const raw = window.localStorage.getItem(NEW_SESSION_DRAFT_STORAGE_KEY)
  if (raw === null) return null
  const draft: unknown = JSON.parse(raw)
  if (!isRecord(draft)) return null
  return { ...draft, savedAt: '<saved-at>' }
}

function readNewSessionDraftTime() {
  const raw = window.localStorage.getItem(NEW_SESSION_DRAFT_STORAGE_KEY)
  if (raw === null) throw new Error('Expected the new session draft')
  const draft: unknown = JSON.parse(raw)
  if (!isRecord(draft) || typeof draft['savedAt'] !== 'string') {
    throw new Error('Expected the saved time')
  }
  const time = formatMessageTime(draft['savedAt'])
  if (time === null) throw new Error('Expected a valid saved time')
  return time
}

function renderApp() {
  const appRoot = createRoot(container)
  root = appRoot
  act(() => {
    appRoot.render(<App />)
  })
}

function clickButton(selector: string) {
  const button = container.querySelector<HTMLButtonElement>(selector)
  if (button === null) throw new Error(`Button not found: ${selector}`)
  act(() => {
    button.click()
  })
}

// A phone opens an item row as its own screen, which links to the conversation.
function openConversationFromItem(row = '[data-session-row]') {
  clickButton(row)
  clickButton('.inbox-item-pane-link')
}

async function pressBackAndWait() {
  const popped = waitForPopState()
  clickButton('[aria-label="Back to Inbox"]')
  await act(async () => {
    await popped
  })
}

async function clickMobileSessionAction(label: string) {
  const trigger = container.querySelector<HTMLButtonElement>(
    'button[aria-label="More actions"]',
  )
  if (trigger === null) {
    throw new Error('Mobile actions trigger not found')
  }
  act(() => {
    trigger.click()
  })
  const item = Array.from(
    document.body.querySelectorAll<HTMLElement>('[role="menuitem"]'),
  ).find((candidate) => candidate.textContent === label)
  if (item === undefined) {
    throw new Error(
      `Menu item not found: ${label}; screen after opening=${String(container.querySelector('.agent-watch-shell')?.getAttribute('data-mobile-screen'))}`,
    )
  }
  await act(async () => {
    item.click()
    await new Promise((resolve) => window.setTimeout(resolve, 0))
  })
}

function renderMobileApp() {
  renderApp()
  act(() => {
    setMobileViewport(true)
  })
}

function swipeMobileInboxRow() {
  const row = container.querySelector<HTMLButtonElement>(
    '.inbox-item-group [data-session-row]',
  )
  if (row === null) throw new Error('Expected the inbox row')
  act(() => {
    row.dispatchEvent(
      new PointerEvent('pointerdown', {
        bubbles: true,
        cancelable: true,
        pointerId: 1,
        pointerType: 'touch',
        clientX: 260,
        clientY: 20,
      }),
    )
    row.dispatchEvent(
      new PointerEvent('pointermove', {
        bubbles: true,
        cancelable: true,
        pointerId: 1,
        pointerType: 'touch',
        clientX: 120,
        clientY: 20,
      }),
    )
    row.dispatchEvent(
      new PointerEvent('pointerup', {
        bubbles: true,
        cancelable: true,
        pointerId: 1,
        pointerType: 'touch',
        clientX: 120,
        clientY: 20,
      }),
    )
  })
}

it('opens the mobile Later sheet from the conversation menu', async () => {
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>().mockImplementation(mockSessionActionFetch),
  )
  renderMobileApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-later', 'Defer the sample request', 'done')],
  })
  // A Done row opens the conversation itself.
  clickButton('.done-toggle')
  clickButton('.done-section [data-session-row]')
  await clickMobileSessionAction('Later')
  await act(async () => {
    await flushAsyncState()
  })
  const laterMenu = container.querySelector<HTMLElement>('.later-menu--mobile')
  const laterSheet = {
    role: laterMenu?.getAttribute('role'),
    label: laterMenu?.getAttribute('aria-label'),
    focusInside: laterMenu?.contains(document.activeElement),
  }
  act(() => {
    container.querySelector<HTMLButtonElement>('.later-menu-cancel')?.click()
  })
  const snapshot = () => ({
    laterSheet,
    closedAfterCancel: container.querySelector('.later-menu--mobile') === null,
  })
  expect(snapshot()).toEqual({
    laterSheet: { role: 'dialog', label: 'Later', focusInside: true },
    closedAfterCancel: true,
  })
})

it('opens the mobile Close confirmation from an inbox row', () => {
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockImplementation(mockSessionActionFetch)
  vi.stubGlobal('fetch', fetchMock)
  renderMobileApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-close', 'Review the sample response')],
  })
  swipeMobileInboxRow()
  act(() => {
    container
      .querySelector<HTMLButtonElement>(
        '[aria-label="Close: Review the sample response"]',
      )
      ?.click()
  })
  const closeConfirmation = {
    role: document
      .querySelector('.session-close-confirmation')
      ?.getAttribute('role'),
    modal: document
      .querySelector('.session-close-confirmation')
      ?.getAttribute('aria-modal'),
    confirmFocused:
      document.activeElement ===
      document.querySelector(
        '.session-close-confirmation .confirm-dialog-confirm',
      ),
    closeRequests: fetchMock.mock.calls.filter(([request]) =>
      requestUrl(request).endsWith('/close'),
    ).length,
  }
  act(() => {
    document
      .querySelector<HTMLButtonElement>('.confirm-dialog-actions button')
      ?.click()
  })

  const snapshot = () => ({
    closeConfirmation,
    confirmationClosed:
      document.querySelector('.session-close-confirmation') === null,
  })
  expect(snapshot()).toEqual({
    closeConfirmation: {
      role: 'alertdialog',
      modal: 'true',
      confirmFocused: true,
      closeRequests: 0,
    },
    confirmationClosed: true,
  })
})

it('saves the active filter from the mobile Save view sheet', async () => {
  renderMobileApp()
  publishSessions({
    revision: 1,
    sessions: [
      session(
        'session-sample',
        'Sample project response',
        'needs_action',
        8,
        'sample project',
      ),
      session(
        'session-other',
        'Another project response',
        'needs_action',
        8,
        'another project',
      ),
    ],
  })
  act(() => {
    container.querySelector<HTMLButtonElement>('.inbox-filter-open')?.click()
  })
  const filterInput = container.querySelector<HTMLInputElement>(
    '[aria-label="Inbox filter query"]',
  )
  if (filterInput === null) throw new Error('Expected the filter input')
  await act(async () => {
    await userEvent.fill(filterInput, 'project:another project')
    await userEvent.keyboard('{Enter}')
  })
  act(() => {
    container.querySelector<HTMLButtonElement>('.inbox-save-view')?.click()
  })
  const nameInput = container.querySelector<HTMLInputElement>(
    '.inbox-save-view-sheet [aria-label="Saved view name"]',
  )
  if (nameInput === null) throw new Error('Expected the mobile view name input')
  const nameFocusedOnOpen = document.activeElement === nameInput
  await act(async () => {
    await userEvent.fill(nameInput, 'Another project')
    await userEvent.keyboard('{Enter}')
  })

  const snapshot = () => ({
    nameFocusedOnOpen,
    views: readSavedInboxViews().views.map(({ name, query }) => ({
      name,
      query,
    })),
  })
  expect(snapshot()).toEqual({
    nameFocusedOnOpen: true,
    views: [{ name: 'Another project', query: 'project:"another project"' }],
  })
})

it('prevents file drags anywhere in the app from navigating away', () => {
  renderApp()
  const dispatchFileEvent = (type: 'dragover' | 'drop') => {
    const event = new Event(type, { bubbles: true, cancelable: true })
    Object.defineProperty(event, 'dataTransfer', {
      value: { types: ['Files'], files: [] },
    })
    act(() => {
      document.body.dispatchEvent(event)
    })
    return event
  }

  const snapshot = () => ({
    dragOverPrevented: dispatchFileEvent('dragover').defaultPrevented,
    dropPrevented: dispatchFileEvent('drop').defaultPrevented,
  })
  expect(snapshot()).toEqual({ dragOverPrevented: true, dropPrevented: true })
})

it('allows non-file drags to keep their default behavior', () => {
  renderApp()
  const dispatchTextEvent = (type: 'dragover' | 'drop') => {
    const event = new Event(type, { bubbles: true, cancelable: true })
    Object.defineProperty(event, 'dataTransfer', {
      value: { types: ['text/plain'], files: [] },
    })
    act(() => {
      document.body.dispatchEvent(event)
    })
    return event
  }

  const snapshot = () => ({
    dragOverPrevented: dispatchTextEvent('dragover').defaultPrevented,
    dropPrevented: dispatchTextEvent('drop').defaultPrevented,
  })
  expect(snapshot()).toEqual({ dragOverPrevented: false, dropPrevented: false })
})

function publishSessions(
  response: SessionsResponse,
  changedSessionIds = response.sessions.map((session) => session.id),
) {
  const onSessions = capturedFeed.onSessions
  if (onSessions === null) {
    throw new Error('The session feed has not started')
  }

  const changedSessionIdsSet = new Set(changedSessionIds)
  const responseSessionIds = new Set(
    response.sessions.map((session) => session.id),
  )
  const changedSessions = response.sessions.filter((session) =>
    changedSessionIdsSet.has(session.id),
  )
  const removedSessionIds = changedSessionIds.filter(
    (id) => !responseSessionIds.has(id),
  )
  act(() => {
    onSessions(response, changedSessionIds, changedSessions, removedSessionIds)
  })
}

function dispatchKey(
  target: EventTarget,
  key: string,
  options: KeyboardEventInit = {},
) {
  const event = new KeyboardEvent('keydown', {
    key,
    bubbles: true,
    cancelable: true,
    ...options,
  })
  target.dispatchEvent(event)
  return event
}

function setPlatform(platform: string) {
  vi.spyOn(navigator, 'platform', 'get').mockReturnValue(platform)
}

it('restores the previous session with browser back and forward', async () => {
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-a', 'First session'),
      session('session-b', 'Second session'),
    ],
  })
  const rows =
    container.querySelectorAll<HTMLButtonElement>('[data-session-row]')
  act(() => {
    rows[0]?.click()
    rows[1]?.click()
  })
  const secondSessionUrl = window.location.search

  await act(async () => {
    await changeHistory('back')
  })
  const previousSession = readSelectedTitle()
  const previousSessionUrl = window.location.search

  await act(async () => {
    await changeHistory('forward')
  })

  const snapshot = () => ({
    previousSession,
    previousSessionUrl,
    forwardedSession: readSelectedTitle(),
    forwardedUrl: window.location.search,
    secondSessionUrl,
  })

  expect(snapshot()).toEqual({
    previousSession: 'First session',
    previousSessionUrl: '?session=session-a',
    forwardedSession: 'Second session',
    forwardedUrl: secondSessionUrl,
    secondSessionUrl: '?session=session-b',
  })
})

it('replaces the session URL while moving with j and k', async () => {
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-a', 'First session'),
      session('session-b', 'Second session'),
      session('session-c', 'Third session'),
    ],
  })
  // Pushes a history entry, so that Back shows whether j and k pushed more.
  act(() => {
    container
      .querySelectorAll<HTMLButtonElement>('[data-session-row]')[1]
      ?.click()
  })
  act(() => {
    dispatchKey(window, 'j')
  })
  const movedForwardUrl = window.location.search
  act(() => {
    dispatchKey(window, 'k')
    dispatchKey(window, 'j')
  })
  const movedSessionUrl = window.location.search

  await act(async () => {
    await changeHistory('back')
  })

  const snapshot = () => ({
    movedForwardUrl,
    movedSessionUrl,
    selectedTitle: readSelectedTitle(),
    returnedUrl: window.location.search,
  })

  expect(snapshot()).toEqual({
    movedForwardUrl: '?session=session-c',
    movedSessionUrl: '?session=session-c',
    selectedTitle: 'First session',
    returnedUrl: '?session=session-a',
  })
})

it('persists the selected Inbox sort and moves with the visible project order', async () => {
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-alpha', 'Alpha session', 'needs_action', 8, 'alpha'),
      session('session-zeta', 'Zeta session', 'needs_action', 8, 'zeta'),
      session('session-beta', 'Beta session', 'needs_action', 8, 'beta'),
    ],
  })
  const trigger = container.querySelector<HTMLButtonElement>(
    '.inbox-sort-trigger',
  )
  if (trigger === null) throw new Error('Expected Inbox sort trigger')

  await act(async () => userEvent.click(trigger))
  const projectOption = Array.from(
    container.querySelectorAll<HTMLButtonElement>('[role="menuitemradio"]'),
  ).find((option) => option.innerText.includes('Project'))
  if (projectOption === undefined) {
    throw new Error('Expected Project sort option')
  }
  await act(async () => userEvent.click(projectOption))

  const alphaRow = Array.from(
    container.querySelectorAll<HTMLButtonElement>('[data-session-row]'),
  ).find((row) => row.innerText.includes('Alpha session'))
  if (alphaRow === undefined) throw new Error('Expected Alpha session row')
  // userEvent re-queries by accessible name, which includes the ticking session age
  act(() => {
    alphaRow.click()
  })
  act(() => {
    dispatchKey(window, 'j')
  })

  const snapshot = () => ({
    storedSort: window.localStorage.getItem('agent-watch-web:inbox-sort'),
    visibleTitles: readSessionTitles(),
    selectedTitle: readSelectedTitle(),
  })
  expect(snapshot()).toEqual({
    storedSort: 'project',
    visibleTitles: ['Alpha session', 'Beta session', 'Zeta session'],
    selectedTitle: 'Beta session',
  })
})

it('moves j and k over listed rows only, adding Done once it is opened', () => {
  window.localStorage.setItem('agent-watch-web:inbox-sort', 'project')
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-zeta', 'Zeta request', 'needs_action', 8, 'zeta'),
      session('session-alpha', 'Alpha request', 'needs_action', 8, 'alpha'),
      session('session-waiting', 'Waiting session', 'waiting', 8, 'beta'),
      session('session-work', 'Working session', 'in_progress', 8, 'beta'),
      session('session-done', 'Done session', 'done', 8, 'beta'),
    ],
  })
  const press = (key: string) => {
    act(() => {
      dispatchKey(window, key)
    })
    return readSelectedTitle()
  }

  const folded = [press('j'), press('j'), press('k')]
  clickButton('.done-toggle')
  const opened = [press('j'), press('j'), press('k')]

  const snapshot = () => ({ folded, opened })
  expect(snapshot()).toEqual({
    folded: ['Zeta request', 'Zeta request', 'Alpha request'],
    opened: ['Zeta request', 'Done session', 'Zeta request'],
  })
})

it.each([
  ['desktop', false],
  ['mobile', true],
])(
  'does not scroll the selected row when %s Done is opened',
  (_device, mobile) => {
    const scrollIntoView = vi.spyOn(HTMLElement.prototype, 'scrollIntoView')
    setMobileViewport(mobile)
    window.history.replaceState(null, '', '/?session=session-selected')
    renderApp()
    publishSessions({
      revision: 1,
      sessions: [
        session('session-selected', 'Selected session'),
        session('session-done', 'Done session', 'done'),
      ],
    })
    scrollIntoView.mockClear()

    clickButton('.done-toggle')

    const snapshot = () => ({
      selectedTitle: readSelectedTitle(),
      listed: readSessionTitles(),
      scrollOptions: scrollIntoView.mock.calls.map(([options]) => options),
    })
    expect(snapshot()).toEqual({
      selectedTitle: 'Selected session',
      listed: ['Selected session', 'Done session'],
      scrollOptions: [],
    })
  },
)

it('scrolls the selected row when the Inbox sort changes', () => {
  const scrollIntoView = vi.spyOn(HTMLElement.prototype, 'scrollIntoView')
  window.history.replaceState(null, '', '/?session=session-selected')
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session(
        'session-selected',
        'Selected session',
        'needs_action',
        8,
        'zeta',
      ),
      session('session-alpha', 'Alpha session', 'needs_action', 8, 'alpha'),
    ],
  })

  act(() => {
    container.querySelector<HTMLButtonElement>('.inbox-sort-trigger')?.click()
  })
  scrollIntoView.mockClear()
  const projectOption = Array.from(
    container.querySelectorAll<HTMLButtonElement>('[role="menuitemradio"]'),
  ).find((option) => option.textContent.includes('Project'))
  if (projectOption === undefined) throw new Error('Expected the Project sort')
  act(() => {
    projectOption.click()
  })

  const snapshot = () => ({
    selectedTitle: readSelectedTitle(),
    sort: container.querySelector('.inbox-sort-trigger strong')?.textContent,
    scrollOptions: scrollIntoView.mock.calls.map(([options]) => options),
  })
  expect(snapshot()).toEqual({
    selectedTitle: 'Selected session',
    sort: 'Project',
    scrollOptions: [{ block: 'nearest' }],
  })
})

it('scrolls the selected row when the Inbox filter changes', async () => {
  const scrollIntoView = vi.spyOn(HTMLElement.prototype, 'scrollIntoView')
  window.history.replaceState(null, '', '/?session=session-selected')
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session(
        'session-selected',
        'Selected session',
        'needs_action',
        8,
        'zeta',
      ),
      session('session-alpha', 'Alpha session', 'needs_action', 8, 'alpha'),
    ],
  })
  scrollIntoView.mockClear()

  act(() => {
    container.querySelector<HTMLButtonElement>('.inbox-filter-open')?.click()
  })
  const filterInput = container.querySelector<HTMLInputElement>(
    '[aria-label="Inbox filter query"]',
  )
  if (filterInput === null) throw new Error('Expected the Inbox filter input')
  await act(async () => {
    await userEvent.fill(filterInput, 'project:zeta')
    await userEvent.keyboard('{Enter}')
  })

  const snapshot = () => ({
    selectedTitle: readSelectedTitle(),
    scrollOptions: scrollIntoView.mock.calls.map(([options]) => options),
  })
  expect(snapshot()).toEqual({
    selectedTitle: 'Selected session',
    scrollOptions: [{ block: 'nearest' }],
  })
})

it('opens the Inbox from a ?view=board URL, and drops view on leaving', () => {
  window.history.replaceState(null, '', '/?view=board')
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-a', 'First session')],
  })
  const opened = readDesktopScreen()

  clickButton('.repository-nav .nav-row-button:has([title="First session"])')

  const snapshot = () => ({ opened, url: window.location.search })
  expect(snapshot()).toEqual({
    opened: {
      activeView: 'Inbox',
      inboxList: true,
      conversationTitle: null,
      shadedRows: [],
    },
    url: '?session=session-a&screen=conversation',
  })
})

it('opens the session and screen encoded in a mobile URL', () => {
  window.history.replaceState(
    null,
    '',
    '/?session=session-b&screen=conversation',
  )
  mobileViewportMatches = true
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-a', 'First session'),
      session('session-b', 'Second session'),
    ],
  })

  const snapshot = () => ({
    selectedTitle: readSelectedTitle(),
    screen: container
      .querySelector('.agent-watch-shell')
      ?.getAttribute('data-mobile-screen'),
    conversationTitle: container.querySelector('.conversation-pane h1')
      ?.textContent,
    url: window.location.search,
  })

  expect(snapshot()).toEqual({
    selectedTitle: 'Second session',
    screen: 'conversation',
    conversationTitle: 'Second session',
    url: '?session=session-b&screen=conversation',
  })
})

it('clears a pending message link when returning to the mobile inbox', () => {
  window.history.replaceState(
    {
      agentWatchSessionHistory: {
        previousNavigation: {
          selectedId: 'fixture-session',
          messageId: 'fixture-previous-message',
          view: 'inbox',
          conversationOpen: false,
          newSessionMode: null,
        },
      },
    },
    '',
    '/?session=fixture-session&message=fixture-message',
  )
  mobileViewportMatches = true
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('fixture-session', 'Linked session')],
  })
  const backButton = container.querySelector<HTMLButtonElement>(
    '[aria-label="Back to Inbox"]',
  )
  act(() => {
    backButton?.click()
  })

  const snapshot = () => ({
    screen: container
      .querySelector('.agent-watch-shell')
      ?.getAttribute('data-mobile-screen'),
    url: window.location.search,
  })

  expect(snapshot()).toEqual({
    screen: 'inbox',
    url: '?session=fixture-session',
  })
})

it.each([
  {
    role: 'user',
    mobile: false,
    message: {
      type: 'user' as const,
      id: 'fixture-user-message',
      text: 'A linked user message.',
    },
  },
  {
    role: 'user',
    mobile: true,
    message: {
      type: 'user' as const,
      id: 'fixture-user-message',
      text: 'A linked user message.',
    },
  },
  {
    role: 'assistant',
    mobile: false,
    message: {
      type: 'assistant' as const,
      id: 'fixture-assistant-message',
      text: 'A linked assistant message.',
    },
  },
  {
    role: 'assistant',
    mobile: true,
    message: {
      type: 'assistant' as const,
      id: 'fixture-assistant-message',
      text: 'A linked assistant message.',
    },
  },
])(
  'lands on a loaded $role message for mobile=$mobile',
  async ({ mobile, message }) => {
    window.history.replaceState(
      null,
      '',
      `/?session=fixture-session&message=${message.id}`,
    )
    mobileViewportMatches = mobile
    const initialResponse = {
      messages: [message],
      backgroundTasks: [],
      start: 0,
      total: 1,
      hasUnansweredProposal: false,
      activeQuestionIndex: null,
      stableStart: 0,
      stableEnd: 1,
      stableDigest: 'fixture-digest',
    }
    const fetcher = vi.fn<typeof fetch>((input) => {
      const url = requestUrl(input)
      if (
        url === `/api/sessions/fixture-session/messages?around=${message.id}`
      ) {
        return Promise.resolve(mockJsonResponse(initialResponse))
      }
      if (url === '/api/sessions/fixture-session/messages?limit=100') {
        return Promise.resolve(mockJsonResponse(initialResponse))
      }
      if (url === '/api/sessions/fixture-session/actions') {
        return Promise.resolve(
          mockJsonResponse({
            message: true,
            answerQuestion: true,
            permission: { approve: true, reject: true },
            openInTerminal: true,
            interrupt: true,
            rewind: false,
          }),
        )
      }
      return mockPendingResponse()
    })
    vi.stubGlobal('fetch', fetcher)
    const scrollIntoView = vi
      .spyOn(HTMLElement.prototype, 'scrollIntoView')
      .mockImplementation(() => undefined)
    renderApp()
    publishSessions({
      revision: 1,
      sessions: [session('fixture-session', 'Linked session')],
    })
    await flushAppUpdates()

    const target = container.querySelector<HTMLElement>(
      `[data-message-id="${message.id}"]`,
    )
    const scrollOptions = scrollIntoView.mock.calls.flatMap(
      ([options], index) =>
        scrollIntoView.mock.contexts[index] === target ? [options] : [],
    )
    const snapshot = () => ({
      targetLoaded: target !== null,
      highlighted:
        target?.getAttribute('data-conversation-message-highlighted') ?? null,
      scrollOptions,
      url: window.location.search,
      mobileScreen:
        container
          .querySelector('.agent-watch-shell')
          ?.getAttribute('data-mobile-screen') ?? null,
    })

    expect(snapshot()).toEqual({
      targetLoaded: true,
      highlighted: 'true',
      scrollOptions: [{ block: 'center', behavior: 'instant' }],
      url: '?session=fixture-session&screen=conversation',
      mobileScreen: mobile ? 'conversation' : 'inbox',
    })
  },
)

it.each([
  { lookupResult: '404 response' },
  { lookupResult: '200 response without the target ID' },
])(
  'opens the latest messages when the link target is outside the loaded page ($lookupResult)',
  async ({ lookupResult }) => {
    window.history.replaceState(
      null,
      '',
      '/?session=fixture-session&message=fixture-not-loaded',
    )
    const latestMessage = {
      type: 'assistant' as const,
      id: 'fixture-latest-message',
      text: 'The latest loaded message.',
    }
    const latestConversation = {
      messages: [latestMessage],
      backgroundTasks: [],
      start: 0,
      total: 101,
      hasUnansweredProposal: false,
      activeQuestionIndex: null,
      stableStart: 0,
      stableEnd: 1,
      stableDigest: 'fixture-digest',
    }
    const linkedLookupResponse = () =>
      lookupResult === '404 response'
        ? mockJsonResponse({ error: 'message_not_found' }, 404)
        : mockJsonResponse({ ...latestConversation, messages: [] })
    let aroundRequestCount = 0
    const reopenedLookup: {
      resolve: ((response: Response) => void) | null
    } = { resolve: null }
    const fetcher = vi.fn<typeof fetch>((input) => {
      const url = requestUrl(input)
      const parsedUrl = new URL(url, 'http://localhost')
      if (
        parsedUrl.pathname === '/api/sessions/fixture-session/messages' &&
        parsedUrl.searchParams.get('around') === 'fixture-not-loaded'
      ) {
        aroundRequestCount += 1
        if (aroundRequestCount === 2) {
          return new Promise<Response>((resolve) => {
            reopenedLookup.resolve = resolve
          })
        }
        return Promise.resolve(linkedLookupResponse())
      }
      if (
        url === '/api/sessions/fixture-session/messages?limit=100' ||
        url ===
          '/api/sessions/fixture-session/messages?from=0&stableStart=0&stableEnd=1&stableDigest=fixture-digest'
      ) {
        return Promise.resolve(mockJsonResponse(latestConversation))
      }
      if (url === '/api/sessions/fixture-session/actions') {
        return Promise.resolve(
          mockJsonResponse({
            message: true,
            answerQuestion: true,
            permission: { approve: true, reject: true },
            openInTerminal: true,
            interrupt: true,
            rewind: false,
          }),
        )
      }
      return mockPendingResponse()
    })
    vi.stubGlobal('fetch', fetcher)
    const scrollIntoView = vi
      .spyOn(HTMLElement.prototype, 'scrollIntoView')
      .mockImplementation(() => undefined)
    renderApp()
    publishSessions({
      revision: 1,
      sessions: [session('fixture-session', 'Linked session')],
    })
    await flushAppUpdates()

    const latestTarget = container.querySelector<HTMLElement>(
      `[data-message-id="${latestMessage.id}"]`,
    )
    const scrollOptions = scrollIntoView.mock.calls.flatMap(
      ([options], index) =>
        scrollIntoView.mock.contexts[index] === latestTarget ? [options] : [],
    )
    const snapshot = () => ({
      latestMessageVisible:
        latestTarget?.querySelector('.markdown-message')?.textContent,
      linkedMessageLoaded:
        container.querySelector('[data-message-id="fixture-not-loaded"]') !==
        null,
      missingMessageNotice:
        container.querySelector('.conversation-link-missing-notice')
          ?.textContent ?? null,
      composerAvailable:
        container.querySelector<HTMLTextAreaElement>('[aria-label="Message"]')
          ?.disabled === false,
      highlighted:
        latestTarget?.getAttribute('data-conversation-message-highlighted') ??
        null,
      scrollOptions,
      url: window.location.search,
    })

    expect(snapshot()).toEqual({
      latestMessageVisible: 'The latest loaded message.',
      linkedMessageLoaded: false,
      missingMessageNotice:
        'The linked message is no longer in this sessionShowing the latest messages.',
      composerAvailable: true,
      highlighted: null,
      scrollOptions: [],
      url: '?session=fixture-session&screen=conversation',
    })

    const dismissButton = container.querySelector<HTMLButtonElement>(
      '.conversation-link-missing-dismiss',
    )
    if (dismissButton === null) {
      throw new Error('The missing message notice has no dismiss button')
    }
    await userEvent.click(dismissButton)
    window.history.pushState(
      null,
      '',
      '/?session=fixture-session&message=fixture-not-loaded',
    )
    act(() => {
      window.dispatchEvent(new PopStateEvent('popstate'))
    })
    await flushAppUpdates()
    const pendingLookupSnapshot = () => ({
      aroundRequestCount,
      notice:
        container.querySelector('.conversation-link-missing-notice')
          ?.textContent ?? null,
      url: window.location.search,
    })
    expect(pendingLookupSnapshot()).toEqual({
      aroundRequestCount: 2,
      notice: null,
      url: '?session=fixture-session&message=fixture-not-loaded',
    })

    const resolveLookup = reopenedLookup.resolve
    if (resolveLookup === null) {
      throw new Error('The reopened message lookup has no pending response')
    }
    act(() => {
      resolveLookup(linkedLookupResponse())
    })
    await flushAppUpdates()

    const reopenedSnapshot = () => ({
      aroundRequestCount,
      missingMessageNotice:
        container.querySelector('.conversation-link-missing-notice')
          ?.textContent ?? null,
      url: window.location.search,
    })
    expect(reopenedSnapshot()).toEqual({
      aroundRequestCount: 2,
      missingMessageNotice:
        'The linked message is no longer in this sessionShowing the latest messages.',
      url: '?session=fixture-session&screen=conversation',
    })
  },
)

it('clears the missing linked message notice when switching sessions', async () => {
  const firstSession = session('fixture-first-session', 'First session')
  const secondSession = session('fixture-second-session', 'Second session')
  const firstMessage = {
    type: 'assistant' as const,
    id: 'fixture-first-message',
    text: 'Message in the first session.',
  }
  const secondMessage = {
    type: 'assistant' as const,
    id: 'fixture-second-message',
    text: 'Message in the second session.',
  }
  const firstConversation = {
    messages: [firstMessage],
    backgroundTasks: [],
    start: 0,
    total: 1,
    hasUnansweredProposal: false,
    activeQuestionIndex: null,
    stableStart: 0,
    stableEnd: 1,
    stableDigest: 'first-session-digest',
  }
  const secondConversation = {
    messages: [secondMessage],
    backgroundTasks: [],
    start: 0,
    total: 1,
    hasUnansweredProposal: false,
    activeQuestionIndex: null,
    stableStart: 0,
    stableEnd: 1,
    stableDigest: 'second-session-digest',
  }
  window.history.replaceState(
    null,
    '',
    '/?session=fixture-first-session&message=fixture-missing-message',
  )
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (
      url ===
      '/api/sessions/fixture-first-session/messages?around=fixture-missing-message'
    ) {
      return Promise.resolve(
        mockJsonResponse({ error: 'message_not_found' }, 404),
      )
    }
    if (
      url === '/api/sessions/fixture-first-session/messages?limit=100' ||
      url ===
        '/api/sessions/fixture-first-session/messages?from=0&stableStart=0&stableEnd=1&stableDigest=first-session-digest'
    ) {
      return Promise.resolve(mockJsonResponse(firstConversation))
    }
    if (
      url === '/api/sessions/fixture-second-session/messages?limit=100' ||
      url ===
        '/api/sessions/fixture-second-session/messages?from=0&stableStart=0&stableEnd=1&stableDigest=second-session-digest'
    ) {
      return Promise.resolve(mockJsonResponse(secondConversation))
    }
    if (
      url === '/api/sessions/fixture-first-session/actions' ||
      url === '/api/sessions/fixture-second-session/actions'
    ) {
      return Promise.resolve(
        mockJsonResponse({
          message: true,
          answerQuestion: true,
          permission: { approve: true, reject: true },
          openInTerminal: true,
          interrupt: true,
          rewind: false,
        }),
      )
    }
    return mockPendingResponse()
  })
  vi.stubGlobal('fetch', fetcher)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [firstSession, secondSession],
  })
  await flushAppUpdates()
  const missingNoticeBeforeSwitch =
    container.querySelector('.conversation-link-missing-notice')?.textContent ??
    null

  window.history.pushState(
    null,
    '',
    '/?session=fixture-second-session&screen=conversation',
  )
  act(() => {
    window.dispatchEvent(new PopStateEvent('popstate'))
  })
  await flushAppUpdates()

  const snapshot = () => ({
    missingNoticeBeforeSwitch,
    secondSessionMessage:
      container.querySelector(
        `[data-message-id="${secondMessage.id}"] .markdown-message`,
      )?.textContent ?? null,
    missingMessageNotice:
      container.querySelector('.conversation-link-missing-notice')
        ?.textContent ?? null,
    url: window.location.search,
  })
  expect(snapshot()).toEqual({
    missingNoticeBeforeSwitch:
      'The linked message is no longer in this sessionShowing the latest messages.',
    secondSessionMessage: 'Message in the second session.',
    missingMessageNotice: null,
    url: '?session=fixture-second-session&screen=conversation',
  })
})

it('retries a failed message lookup when the same link is opened again', async () => {
  const linkedMessageId = 'fixture-retried-linked-message'
  window.history.replaceState(
    null,
    '',
    `/?session=fixture-session&message=${linkedMessageId}`,
  )
  const linkedMessage = {
    type: 'assistant' as const,
    id: linkedMessageId,
    text: 'The linked message is available now.',
  }
  const latestMessages = Array.from({ length: 100 }, (_, index) => ({
    type: 'assistant' as const,
    id: `fixture-retry-latest-${String(index)}`,
    text: `Latest message ${String(index)}.`,
  }))
  const epoch = 'fixture-retry-message-epoch'
  const latestResponse = {
    messages: latestMessages,
    backgroundTasks: [],
    start: 1,
    total: 101,
    hasUnansweredProposal: false,
    activeQuestionIndex: null,
    epoch,
    stableStart: 1,
    stableEnd: 101,
    stableDigest: 'fixture-retry-message-digest',
  }
  let aroundRequestCount = 0
  let latestPollCount = 0
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.endsWith(`/messages?around=${linkedMessageId}`)) {
      aroundRequestCount += 1
      return Promise.resolve(
        aroundRequestCount === 1
          ? mockJsonResponse({ error: 'Temporary lookup failure.' }, 503)
          : mockJsonResponse({
              messages: [linkedMessage],
              backgroundTasks: [],
              start: 0,
              total: 101,
              newerCount: 100,
              hasUnansweredProposal: false,
              activeQuestionIndex: null,
              epoch,
            }),
      )
    }
    if (url.endsWith('/messages?limit=100')) {
      return Promise.resolve(mockJsonResponse(latestResponse))
    }
    if (url.includes('stableDigest=fixture-retry-message-digest')) {
      latestPollCount += 1
      return Promise.resolve(mockJsonResponse(latestResponse))
    }
    if (url === '/api/sessions/fixture-session/actions') {
      return Promise.resolve(
        mockJsonResponse({
          message: true,
          answerQuestion: true,
          permission: { approve: true, reject: true },
          openInTerminal: true,
          interrupt: true,
          rewind: false,
        }),
      )
    }
    return mockPendingResponse()
  })
  vi.stubGlobal('fetch', fetcher)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('fixture-session', 'Linked session')],
  })
  await flushAppUpdates()
  const urlAfterInitialFailure = window.location.search

  publishSessions({
    revision: 2,
    sessions: [session('fixture-session', 'Linked session')],
  })
  await flushAppUpdates()
  const aroundRequestCountAfterPoll = aroundRequestCount
  const latestPollObserved = latestPollCount > 0
  const alertAfterPoll =
    container.querySelector('[role="alert"]')?.textContent ?? null

  window.history.pushState(null, '', window.location.href)
  act(() => {
    window.dispatchEvent(new PopStateEvent('popstate'))
  })
  await flushAppUpdates()

  const snapshot = () => ({
    urlAfterInitialFailure,
    aroundRequestCountAfterPoll,
    latestPollObserved,
    alertAfterPoll,
    aroundRequestCount,
    linkedMessageVisible:
      container.querySelector(`[data-message-id="${linkedMessageId}"]`) !==
      null,
    linkedMessageHighlighted:
      container
        .querySelector(`[data-message-id="${linkedMessageId}"]`)
        ?.getAttribute('data-conversation-message-highlighted') ?? null,
    alert: container.querySelector('[role="alert"]')?.textContent ?? null,
    url: window.location.search,
  })
  expect(snapshot()).toEqual({
    urlAfterInitialFailure: `?session=fixture-session&message=${linkedMessageId}`,
    aroundRequestCountAfterPoll: 1,
    latestPollObserved: true,
    alertAfterPoll:
      'Could not open the linked message. Reopen the link to retry.',
    aroundRequestCount: 2,
    linkedMessageVisible: true,
    linkedMessageHighlighted: 'true',
    alert: null,
    url: '?session=fixture-session&screen=conversation',
  })
})

it.each([{ mobile: false }, { mobile: true }])(
  'opens an older linked message, fills the gap, and returns to latest for mobile=$mobile',
  async ({ mobile }) => {
    window.history.replaceState(
      null,
      '',
      '/?session=fixture-session&message=fixture-linked-message',
    )
    mobileViewportMatches = mobile
    vi.stubGlobal('IntersectionObserver', undefined)
    const linkedMessages = Array.from({ length: 41 }, (_, index) =>
      index === 20
        ? {
            type: 'user' as const,
            id: 'fixture-linked-message',
            text: 'Please keep this decision in view.',
          }
        : {
            type: 'assistant' as const,
            text: `Context message ${String(index)}.`,
          },
    )
    const tailMessages = Array.from({ length: 100 }, (_, index) => ({
      type: index === 1 ? ('user' as const) : ('assistant' as const),
      id: `fixture-latest-${String(index)}`,
      text: `Latest context ${String(index)}.`,
    }))
    const latestMessage = {
      type: 'assistant' as const,
      id: 'fixture-latest-new',
      text: 'A new message arrived while the gap was open.',
    }
    const polledMessages = [
      ...Array.from({ length: 100 }, (_, index) => ({
        type: 'assistant' as const,
        id: `fixture-polled-${String(index)}`,
        text: `Polled message ${String(index)}.`,
      })),
      latestMessage,
    ]
    let hasPolledNewMessage = false
    const olderMessages = Array.from({ length: 20 }, (_, index) => ({
      type: 'assistant' as const,
      id: `fixture-older-${String(index)}`,
      text: `Older context ${String(index)}.`,
    }))
    const gapMessages = Array.from({ length: 39 }, (_, index) => ({
      type: 'assistant' as const,
      id: `fixture-gap-${String(index)}`,
      text: `Gap message ${String(index)}.`,
    }))
    const fetcher = vi.fn<typeof fetch>((input) => {
      const url = requestUrl(input)
      if (
        url ===
        '/api/sessions/fixture-session/messages?around=fixture-linked-message'
      ) {
        return Promise.resolve(
          mockJsonResponse({
            messages: linkedMessages,
            backgroundTasks: [],
            start: 0,
            total: 180,
            newerCount: 139,
            hasUnansweredProposal: false,
            activeQuestionIndex: null,
            epoch: 'fixture-epoch',
            olderCursor: 'fixture-older-cursor',
          }),
        )
      }
      if (url === '/api/sessions/fixture-session/messages?limit=100') {
        return Promise.resolve(
          mockJsonResponse({
            messages: tailMessages,
            backgroundTasks: [],
            start: 80,
            total: 180,
            hasUnansweredProposal: false,
            activeQuestionIndex: null,
            epoch: 'fixture-epoch',
            stableStart: 80,
            stableEnd: 180,
            stableDigest: 'fixture-latest-digest',
          }),
        )
      }
      if (
        url ===
        '/api/sessions/fixture-session/messages?from=41&limit=100&epoch=fixture-epoch'
      ) {
        return Promise.resolve(
          mockJsonResponse({
            messages: gapMessages,
            backgroundTasks: [],
            start: 41,
            total: 180,
            hasUnansweredProposal: false,
            activeQuestionIndex: null,
            epoch: 'fixture-epoch',
          }),
        )
      }
      if (
        url ===
        '/api/sessions/fixture-session/messages?olderCursor=fixture-older-cursor&limit=100&epoch=fixture-epoch'
      ) {
        return Promise.resolve(
          mockJsonResponse({
            messages: olderMessages,
            backgroundTasks: [],
            start: 0,
            total: 200,
            olderCursor: 'fixture-older-cursor-next',
            hasUnansweredProposal: false,
            activeQuestionIndex: null,
            epoch: 'fixture-older-epoch',
          }),
        )
      }
      if (
        url.startsWith(
          '/api/sessions/fixture-session/messages?from=80&epoch=fixture-epoch',
        ) &&
        url.includes('stableDigest=fixture-latest-digest')
      ) {
        return Promise.resolve(
          mockJsonResponse({
            messages: hasPolledNewMessage
              ? [...tailMessages, ...polledMessages]
              : tailMessages,
            backgroundTasks: [],
            start: 80,
            total: hasPolledNewMessage ? 281 : 180,
            hasUnansweredProposal: false,
            activeQuestionIndex: null,
            epoch: 'fixture-epoch',
            stableStart: 80,
            stableEnd: hasPolledNewMessage ? 281 : 180,
            stableDigest: hasPolledNewMessage
              ? 'fixture-latest-digest-after'
              : 'fixture-latest-digest',
          }),
        )
      }
      if (url === '/api/sessions/fixture-session/actions') {
        return Promise.resolve(
          mockJsonResponse({
            message: true,
            answerQuestion: true,
            permission: { approve: true, reject: true },
            openInTerminal: true,
            interrupt: true,
            rewind: false,
          }),
        )
      }
      return mockPendingResponse()
    })
    vi.stubGlobal('fetch', fetcher)
    renderApp()
    publishSessions({
      revision: 1,
      sessions: [session('fixture-session', 'Linked session')],
    })
    await flushAppUpdates()
    const target = container.querySelector<HTMLElement>(
      '[data-message-id="fixture-linked-message"]',
    )
    const landedState = () => ({
      highlighted:
        target?.getAttribute('data-conversation-message-highlighted') ?? null,
      gap: container.querySelector('.conversation-message-gap')?.textContent,
      linkedWindow: container.querySelector('[data-linked-window]') !== null,
      url: window.location.search,
      mobileScreen:
        container
          .querySelector('.agent-watch-shell')
          ?.getAttribute('data-mobile-screen') ?? null,
    })
    const landed = landedState()

    act(() => {
      container
        .querySelector<HTMLButtonElement>('.conversation-load-older')
        ?.click()
    })
    await flushAppUpdates()
    const gapAfterLoadingOlderPage =
      container.querySelector('.conversation-message-gap')?.textContent ?? null
    const olderMessageIdsAfterLoadingPage = Array.from(
      container.querySelectorAll('[data-message-id^="fixture-older-"]'),
      (element) => element.getAttribute('data-message-id'),
    )

    const gap = container.querySelector<HTMLElement>(
      '.conversation-message-gap',
    )
    const scrollRoot = gap?.closest('.conversation-scroll')
    if (gap === null || scrollRoot === null || scrollRoot === undefined) {
      throw new Error('The conversation gap is not mounted')
    }
    vi.spyOn(gap, 'getBoundingClientRect').mockReturnValue(
      new DOMRect(0, 120, 20, 100),
    )
    vi.spyOn(scrollRoot, 'getBoundingClientRect').mockReturnValue(
      new DOMRect(0, 0, 200, 100),
    )
    act(() => {
      scrollRoot.dispatchEvent(new Event('scroll'))
    })
    await flushAppUpdates()
    const loadedGapMessages = Array.from(
      container.querySelectorAll('[data-message-id^="fixture-gap-"]'),
      (element) => element.getAttribute('data-message-id'),
    )

    hasPolledNewMessage = true
    publishSessions({
      revision: 2,
      sessions: [session('fixture-session', 'Linked session')],
    })
    await flushAppUpdates()
    const polledState = () => {
      const polledMessageIds = [
        ...Array.from(
          container.querySelectorAll('[data-message-id^="fixture-polled-"]'),
          (element) => element.getAttribute('data-message-id'),
        ),
        ...(container.querySelector('[data-message-id="fixture-latest-new"]')
          ? ['fixture-latest-new']
          : []),
      ]
      return {
        gap:
          container.querySelector('.conversation-message-gap')?.textContent ??
          null,
        newMessage: container.querySelector(
          '[data-message-id="fixture-latest-new"] .markdown-message',
        )?.textContent,
        tailMessageIds: Array.from(
          container.querySelectorAll('[data-message-id^="fixture-latest-"]'),
          (element) => element.getAttribute('data-message-id'),
        ),
        polledMessageIds,
        uniquePolledMessageCount: new Set(polledMessageIds).size,
        loadedGapMessageIds: Array.from(
          container.querySelectorAll('[data-message-id^="fixture-gap-"]'),
          (element) => element.getAttribute('data-message-id'),
        ),
        olderMessageIds: Array.from(
          container.querySelectorAll('[data-message-id^="fixture-older-"]'),
          (element) => element.getAttribute('data-message-id'),
        ),
        aroundRequestCount: fetcher.mock.calls.filter(([input]) =>
          requestUrl(input).includes('messages?around='),
        ).length,
      }
    }
    const afterPoll = polledState()
    const pollDiagnostics = {
      messageRequests: fetcher.mock.calls
        .map(([input]) => requestUrl(input))
        .filter((url) => url.includes('/messages?'))
        .slice(-8),
      renderedMessageIds: Array.from(
        container.querySelectorAll('.conversation-scroll [data-message-id]'),
        (element) => element.getAttribute('data-message-id'),
      ),
      conversationError:
        container.querySelector('.conversation-pane [role="alert"]')
          ?.textContent ?? null,
    }

    // Back to latest shows only away from the bottom. Without the scroll event
    // the pane keeps following the latest and moves back down on any resize.
    Object.defineProperties(scrollRoot, {
      scrollHeight: { configurable: true, value: 1000 },
      clientHeight: { configurable: true, value: 100 },
      // Not near the top, where scrolling loads older messages.
      scrollTop: { configurable: true, writable: true, value: 500 },
    })
    act(() => {
      scrollRoot.dispatchEvent(new Event('scroll'))
    })
    clickButton('.conversation-back-to-latest')
    await flushAppUpdates()
    const latestState = () => ({
      linkedMessageVisible:
        container.querySelector(
          '[data-message-id="fixture-linked-message"]',
        ) !== null,
      remainingGapMessageCount: container.querySelectorAll(
        '[data-message-id^="fixture-gap-"]',
      ).length,
      latestMessages: Array.from(
        container.querySelectorAll<HTMLElement>(
          '[data-message-id^="fixture-latest-"], [data-message-id^="fixture-polled-"]',
        ),
        (element) => element.dataset['messageId'],
      ),
    })
    const afterBackToLatest = latestState()
    const finalState = () => ({
      landed,
      gapAfterLoadingOlderPage,
      olderMessageIdsAfterLoadingPage,
      loadedGapMessages,
      afterPoll,
      afterBackToLatest,
    })
    const actualFinalState = finalState()
    expect(
      actualFinalState,
      `Linked conversation diagnostics: ${JSON.stringify({ state: actualFinalState, ...pollDiagnostics })}`,
    ).toEqual({
      landed: {
        highlighted: 'true',
        gap: '39 messages not loaded · they load when you scroll here',
        linkedWindow: true,
        url: '?session=fixture-session&screen=conversation',
        mobileScreen: mobile ? 'conversation' : 'inbox',
      },
      gapAfterLoadingOlderPage:
        '39 messages not loaded · they load when you scroll here',
      olderMessageIdsAfterLoadingPage: olderMessages.map(({ id }) => id),
      loadedGapMessages: gapMessages.map(({ id }) => id),
      afterPoll: {
        gap: null,
        newMessage: latestMessage.text,
        tailMessageIds: [...tailMessages.map(({ id }) => id), latestMessage.id],
        polledMessageIds: polledMessages.map(({ id }) => id),
        uniquePolledMessageCount: polledMessages.length,
        loadedGapMessageIds: gapMessages.map(({ id }) => id),
        olderMessageIds: olderMessages.map(({ id }) => id),
        aroundRequestCount: 1,
      },
      afterBackToLatest: {
        linkedMessageVisible: false,
        remainingGapMessageCount: 0,
        latestMessages: [
          ...tailMessages.map(({ id }) => id),
          ...polledMessages.map(({ id }) => id),
        ],
      },
    })
  },
)

it('uses browser back when Inbox is the previous entry for the same session', async () => {
  window.history.replaceState(null, '', '/?session=session-b')
  window.history.pushState(null, '', '/?session=session-a')
  mobileViewportMatches = true
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-a', 'First session', 'done'),
      session('session-b', 'Second session'),
    ],
  })
  // A Done row opens the conversation itself.
  clickButton('.done-toggle')
  clickButton('.done-section [data-session-row]')

  const returnedFromConversation = waitForPopState()
  act(() => {
    container
      .querySelector<HTMLButtonElement>('[aria-label="Back to Inbox"]')
      ?.click()
  })
  await act(async () => {
    await returnedFromConversation
  })
  const inboxUrl = window.location.search

  await act(async () => {
    await changeHistory('back')
  })

  const snapshot = () => ({
    inboxUrl,
    previousUrl: window.location.search,
    previousSelection: readSelectedTitle(),
    previousScreen: container
      .querySelector('.agent-watch-shell')
      ?.getAttribute('data-mobile-screen'),
  })
  expect(snapshot()).toEqual({
    inboxUrl: '?session=session-a',
    previousUrl: '?session=session-b',
    previousSelection: 'Second session',
    previousScreen: 'inbox',
  })
})

it('replaces the conversation URL when it has no matching Inbox history', async () => {
  window.history.replaceState(null, '', '/?session=session-b')
  window.history.pushState(null, '', '/?session=session-a&screen=conversation')
  mobileViewportMatches = true
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-a', 'First session'),
      session('session-b', 'Second session'),
    ],
  })

  act(() => {
    container
      .querySelector<HTMLButtonElement>('[aria-label="Back to Inbox"]')
      ?.click()
  })
  const inboxUrl = window.location.search

  await act(async () => {
    await changeHistory('back')
  })

  const snapshot = () => ({
    inboxUrl,
    previousUrl: window.location.search,
    previousSelection: readSelectedTitle(),
    previousScreen: container
      .querySelector('.agent-watch-shell')
      ?.getAttribute('data-mobile-screen'),
  })
  expect(snapshot()).toEqual({
    inboxUrl: '?session=session-a',
    previousUrl: '?session=session-b',
    previousSelection: 'Second session',
    previousScreen: 'inbox',
  })
})

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  vi.stubGlobal('fetch', () => new Promise(() => undefined))
  vi.stubGlobal('matchMedia', matchMediaMock)
  setPlatform('Linux x86_64')
  mobileViewportMatches = false
  wideViewportMatches = false
  window.localStorage.removeItem('agent-watch:session-info-pinned')
  window.history.replaceState(null, '', '/')
  window.localStorage.removeItem('agent-watch-web:inbox-sort')
  window.localStorage.removeItem('agent-watch-web:saved-inbox-views')
  window.localStorage.removeItem(NEW_SESSION_DRAFT_STORAGE_KEY)
  mediaQueries.clear()
  container = document.createElement('div')
  document.body.append(container)
  capturedFeed.onSessions = null
  capturedFeed.startCount = 0
  capturedFeed.onUpdateAvailable = null
  capturedFeed.onUsage = null
  capturedFeed.onUsageError = null
})

afterEach(() => {
  const currentRoot = root
  if (currentRoot !== null) {
    act(() => {
      currentRoot.unmount()
    })
  }
  root = null
  window.localStorage.removeItem('agentWatchRecentSessionIds')
  window.localStorage.removeItem('agent-watch:navigation-width')
  window.localStorage.removeItem('agent-watch-web:inbox-sort')
  window.localStorage.removeItem(NEW_SESSION_DRAFT_STORAGE_KEY)
  container.remove()
  window.localStorage.removeItem('agent-watch-web:saved-inbox-views')
  vi.useRealTimers()
  if (visibilityStateDescriptor === undefined) {
    Reflect.deleteProperty(document, 'visibilityState')
  } else {
    Object.defineProperty(
      document,
      'visibilityState',
      visibilityStateDescriptor,
    )
  }
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

it.each([
  {
    screen: 'Inbox',
    viewSelector: '.inbox-view',
    headerSelector: '.mobile-inbox-brand',
  },
  {
    screen: 'conversation',
    viewSelector: '.conversation-pane',
    headerSelector: '.conversation-header',
  },
  {
    screen: 'new session',
    viewSelector: '.new-session-view',
    headerSelector: '.new-session-header',
  },
] as const)(
  'places the phone update after the $screen header',
  async ({ screen, viewSelector, headerSelector }) => {
    if (screen === 'new session') {
      vi.stubGlobal(
        'fetch',
        createSessionLaunchFetcher(
          jsonResponse({ launchId: 'launch-fixture' }),
        ),
      )
    }
    renderMobileApp()
    if (screen === 'conversation') {
      publishSessions({
        revision: 1,
        sessions: [session('session-phone', 'A sample conversation')],
      })
      openConversationFromItem()
    }
    if (screen === 'new session') {
      clickButton('[aria-label="New session"]')
      await waitForDirectoryResults()
    }
    act(() => {
      capturedFeed.onUpdateAvailable?.('fixture-version-next')
    })

    const view = container.querySelector(viewSelector)
    const header = view?.querySelector(headerSelector) ?? null
    const notice = view?.querySelector('.update-notice') ?? null
    const snapshot = () => ({
      noticeVisible: notice !== null,
      followsHeader:
        header !== null &&
        notice !== null &&
        (header.compareDocumentPosition(notice) &
          Node.DOCUMENT_POSITION_FOLLOWING) !==
          0,
      text: notice?.textContent ?? null,
    })

    expect(snapshot()).toEqual({
      noticeVisible: true,
      followsHeader: true,
      text: 'New version vfixture-version-next is ready.Reload',
    })
  },
)

it('hides the phone update until the server reports a different version', () => {
  vi.useFakeTimers()
  setMobileViewport(true)
  renderApp()
  act(() => {
    capturedFeed.onUpdateAvailable?.('fixture-version-next')
  })
  const noticeBeforeDismiss = container.querySelector('.update-notice')
  const mobileHeader = container.querySelector('.mobile-inbox-brand')
  if (noticeBeforeDismiss === null || mobileHeader === null) {
    throw new Error('Update notice not found')
  }
  const noticeFollowsHeader =
    (mobileHeader.compareDocumentPosition(noticeBeforeDismiss) &
      Node.DOCUMENT_POSITION_FOLLOWING) !==
    0
  clickButton('.update-notice-dismiss')
  act(() => {
    capturedFeed.onUpdateAvailable?.('fixture-version-next')
  })
  const noticeAfterDismiss = container.querySelector('.update-notice')
  act(() => {
    capturedFeed.onUpdateAvailable?.('fixture-version-newer')
  })
  const snapshot = () => ({
    noticeBeforeDismiss: noticeBeforeDismiss.textContent,
    noticeFollowsHeader,
    noticeAfterDismiss: noticeAfterDismiss?.textContent ?? null,
    noticeForNextVersion:
      container.querySelector('.update-notice')?.textContent ?? null,
  })
  expect(snapshot()).toEqual({
    noticeBeforeDismiss: 'New version vfixture-version-next is ready.Reload',
    noticeFollowsHeader: true,
    noticeAfterDismiss: null,
    noticeForNextVersion: 'New version vfixture-version-newer is ready.Reload',
  })
})

it('keeps the phone page mounted when an update becomes available', () => {
  renderMobileApp()
  act(() => {
    capturedFeed.onUpdateAvailable?.('fixture-version-next')
  })

  const snapshot = () => ({
    pageMounted: container.querySelector('.agent-watch-shell') !== null,
    noticeText: container.querySelector('.update-notice')?.textContent ?? null,
  })
  expect(snapshot()).toEqual({
    pageMounted: true,
    noticeText: 'New version vfixture-version-next is ready.Reload',
  })
})

it('saves a filtered view, restores it, and opens it from the filter dialog', async () => {
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session(
        'session-sample',
        'Sample project session',
        'needs_action',
        8,
        'sample project',
      ),
      session(
        'session-worker',
        'Worker project session',
        'needs_action',
        8,
        'worker',
      ),
    ],
  })

  act(() => {
    container.querySelector<HTMLButtonElement>('.inbox-filter-open')?.click()
  })
  const filterInput = container.querySelector<HTMLInputElement>(
    '[aria-label="Inbox filter query"]',
  )
  if (filterInput === null) throw new Error('Expected the filter input')
  await act(async () => {
    await userEvent.fill(filterInput, 'project:worker')
    await userEvent.keyboard('{Enter}')
  })
  act(() => {
    container.querySelector<HTMLButtonElement>('.inbox-save-view')?.click()
  })
  const nameInput = container.querySelector<HTMLInputElement>(
    '[aria-label="Saved view name"]',
  )
  if (nameInput === null) throw new Error('Expected the saved view name input')
  await act(async () => {
    await userEvent.fill(nameInput, 'Worker reviews')
    await userEvent.keyboard('{Enter}')
  })

  const persistedView = readSavedInboxViews().views.map(({ name, query }) => ({
    name,
    query,
  }))

  act(() => {
    root?.unmount()
  })
  root = null
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session(
        'session-sample',
        'Sample project session',
        'needs_action',
        8,
        'sample project',
      ),
      session(
        'session-worker',
        'Worker project session',
        'needs_action',
        8,
        'worker',
      ),
    ],
  })
  clickButton('.inbox-filter-open')
  const savedViewNames = readSavedViewNames()
  clickButton('.inbox-filter-view-select')

  const snapshot = () => ({
    persistedView,
    savedViewNames,
    dialogOpen: container.querySelector('.inbox-filter-dialog') !== null,
    activeView: readActiveView(),
    visibleTitles: readSessionTitles(),
  })

  expect(snapshot()).toEqual({
    persistedView: [{ name: 'Worker reviews', query: 'project:worker' }],
    savedViewNames: ['Worker reviews'],
    dialogOpen: false,
    activeView: 'Inbox',
    visibleTitles: ['Worker project session'],
  })
})

it('counts the waiting items of each saved view', () => {
  window.localStorage.setItem(
    'agent-watch-web:saved-inbox-views',
    JSON.stringify([
      { id: 'view-all', name: 'Worker', query: 'project:worker' },
      { id: 'view-question', name: 'Questions', query: 'kind:question' },
      { id: 'view-other', name: 'Other', query: 'project:other' },
    ]),
  )
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      {
        ...session(
          'session-worker',
          'Worker session',
          'needs_action',
          8,
          'worker',
        ),
        waitingItems: [
          { kind: 'Question', since: '2020-01-01T10:00:00.000Z' },
          { kind: 'Error', since: '2020-01-01T11:00:00.000Z' },
        ],
      },
      session('session-later', 'Later session', 'later', 8, 'worker'),
    ],
  })
  clickButton('.inbox-filter-open')

  expect(
    Array.from(
      container.querySelectorAll('.inbox-filter-view-count'),
      (element) => ({
        count: element.textContent,
        className: element.className,
      }),
    ),
  ).toEqual([
    { count: '2', className: 'inbox-filter-view-count is-error' },
    { count: '1', className: 'inbox-filter-view-count is-needs-action' },
    { count: '0', className: 'inbox-filter-view-count' },
  ])
})

it('deletes a saved view from the filter dialog and storage', () => {
  window.localStorage.setItem(
    'agent-watch-web:saved-inbox-views',
    JSON.stringify([
      {
        id: 'saved-view',
        name: 'Sample reviews',
        query: 'project:sample-project',
      },
    ]),
  )
  renderApp()
  clickButton('.inbox-filter-open')
  clickButton('[aria-label="Delete Sample reviews view"]')

  const snapshot = () => ({
    savedViewNames: readSavedViewNames(),
    storedViews: window.localStorage.getItem(
      'agent-watch-web:saved-inbox-views',
    ),
  })

  expect(snapshot()).toEqual({ savedViewNames: [], storedViews: '[]' })
})

it('opens saved views from the mobile inbox', () => {
  window.localStorage.setItem(
    'agent-watch-web:saved-inbox-views',
    JSON.stringify([{ name: 'Worker reviews', query: 'project:worker' }]),
  )
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session(
        'session-sample',
        'Sample project session',
        'needs_action',
        8,
        'sample-project',
      ),
      session(
        'session-worker',
        'Worker project session',
        'needs_action',
        8,
        'worker',
      ),
    ],
  })
  act(() => {
    setMobileViewport(true)
  })
  clickButton('.inbox-filter-open')
  const viewNames = readSavedViewNames()
  clickButton('.inbox-filter-view-select')

  const snapshot = () => ({
    viewNames,
    sheetOpen: container.querySelector('.inbox-filter-mobile-dialog') !== null,
    visibleTitles: readSessionTitles(),
  })

  expect(snapshot()).toEqual({
    viewNames: ['Worker reviews'],
    sheetOpen: false,
    visibleTitles: ['Worker project session'],
  })
})

it('reports a failed save without adding the view', async () => {
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-worker', 'Worker session', 'needs_action', 8, 'worker'),
    ],
  })
  act(() => {
    container.querySelector<HTMLButtonElement>('.inbox-filter-open')?.click()
  })
  const filterInput = container.querySelector<HTMLInputElement>(
    '[aria-label="Inbox filter query"]',
  )
  if (filterInput === null) throw new Error('Expected the filter input')
  await act(async () => {
    await userEvent.fill(filterInput, 'project:worker')
    await userEvent.keyboard('{Enter}')
  })
  act(() => {
    container.querySelector<HTMLButtonElement>('.inbox-save-view')?.click()
  })
  const nameInput = container.querySelector<HTMLInputElement>(
    '[aria-label="Saved view name"]',
  )
  if (nameInput === null) throw new Error('Expected the saved view name input')
  vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
    throw new Error('Storage is unavailable')
  })
  await act(async () => {
    await userEvent.fill(nameInput, 'Worker reviews')
    await userEvent.keyboard('{Enter}')
  })

  clickButton('.inbox-filter-add')

  const snapshot = () => ({
    message: container.querySelector('.load-message.is-error')?.textContent,
    savedViewNames: readSavedViewNames(),
  })

  expect(snapshot()).toEqual({
    message: 'Could not save the view.',
    savedViewNames: [],
  })
})

it('reports a failed delete and keeps the saved view visible', () => {
  window.localStorage.setItem(
    'agent-watch-web:saved-inbox-views',
    JSON.stringify([
      { name: 'Sample reviews', query: 'project:sample-project' },
    ]),
  )
  renderApp()
  vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
    throw new Error('Storage is unavailable')
  })
  clickButton('.inbox-filter-open')
  clickButton('[aria-label="Delete Sample reviews view"]')

  const snapshot = () => ({
    message: container.querySelector('.load-message.is-error')?.textContent,
    savedViewNames: readSavedViewNames(),
    stored: readSavedInboxViews().views.map(({ name, query }) => ({
      name,
      query,
    })),
  })

  expect(snapshot()).toEqual({
    message: 'Could not delete the view.',
    savedViewNames: ['Sample reviews'],
    stored: [{ name: 'Sample reviews', query: 'project:sample-project' }],
  })
})

it('preserves views written to storage after this tab was opened', async () => {
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-worker', 'Worker session', 'needs_action', 8, 'worker'),
    ],
  })
  window.localStorage.setItem(
    'agent-watch-web:saved-inbox-views',
    JSON.stringify([{ name: 'Existing', query: 'project:existing' }]),
  )
  act(() => {
    container.querySelector<HTMLButtonElement>('.inbox-filter-open')?.click()
  })
  const filterInput = container.querySelector<HTMLInputElement>(
    '[aria-label="Inbox filter query"]',
  )
  if (filterInput === null) throw new Error('Expected the filter input')
  await act(async () => {
    await userEvent.fill(filterInput, 'project:worker')
    await userEvent.keyboard('{Enter}')
  })
  act(() => {
    container.querySelector<HTMLButtonElement>('.inbox-save-view')?.click()
  })
  const nameInput = container.querySelector<HTMLInputElement>(
    '[aria-label="Saved view name"]',
  )
  if (nameInput === null) throw new Error('Expected the saved view name input')
  await act(async () => {
    await userEvent.fill(nameInput, 'Worker reviews')
    await userEvent.keyboard('{Enter}')
  })

  const snapshot = () =>
    readSavedInboxViews().views.map(({ name, query }) => ({ name, query }))

  expect(snapshot()).toEqual([
    { name: 'Existing', query: 'project:existing' },
    { name: 'Worker reviews', query: 'project:worker' },
  ])
})

it('switches between the Inbox and conversation at the mobile breakpoint', async () => {
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-a', 'Review the retry policy')],
  })

  act(() => {
    setMobileViewport(true)
  })
  openConversationFromItem()

  const mobileConversation = {
    layout: container
      .querySelector('.agent-watch-shell')
      ?.getAttribute('data-layout'),
    screen: container
      .querySelector('.agent-watch-shell')
      ?.getAttribute('data-mobile-screen'),
    title: container.querySelector('.conversation-pane h1')?.textContent,
    navCount: container.querySelectorAll('.agent-watch-nav').length,
    navSeparatorCount: container.querySelectorAll(
      '[aria-label="Resize navigation and content"]',
    ).length,
  }

  // Back to the item screen, then to the list.
  await pressBackAndWait()
  await pressBackAndWait()
  const mobileInboxScreen = container
    .querySelector('.agent-watch-shell')
    ?.getAttribute('data-mobile-screen')
  act(() => {
    setMobileViewport(false)
  })

  const snapshot = () => ({
    mobileConversation,
    mobileInboxScreen,
    desktopLayout: container
      .querySelector('.agent-watch-shell')
      ?.getAttribute('data-layout'),
    desktopNavCount: container.querySelectorAll('.agent-watch-nav').length,
    desktopNavSeparatorCount: container.querySelectorAll(
      '[aria-label="Resize navigation and content"]',
    ).length,
  })
  expect(snapshot()).toEqual({
    mobileConversation: {
      layout: 'mobile',
      screen: 'conversation',
      title: 'Review the retry policy',
      navCount: 0,
      navSeparatorCount: 0,
    },
    mobileInboxScreen: 'inbox',
    desktopLayout: 'desktop',
    desktopNavCount: 1,
    desktopNavSeparatorCount: 1,
  })
})

it('restores the desktop navigation width after keyboard resizing', () => {
  const storageKey = 'agent-watch:navigation-width'
  window.localStorage.removeItem(storageKey)
  container.style.width = '1200px'
  renderApp()

  const resizeNavigation = () =>
    container.querySelector<HTMLDivElement>(
      '[aria-label="Resize navigation and content"]',
    )
  const separator = resizeNavigation()
  if (separator === null) throw new Error('Expected the navigation separator')

  act(() => {
    separator.dispatchEvent(
      new KeyboardEvent('keydown', {
        key: 'ArrowRight',
        bubbles: true,
        cancelable: true,
      }),
    )
  })

  const resizedWidth = separator.getAttribute('aria-valuenow')
  const storedWidth = window.localStorage.getItem(storageKey)
  act(() => {
    root?.unmount()
  })
  root = null
  renderApp()

  const restoredSeparator = resizeNavigation()
  const snapshot = () => ({
    resizedWidth,
    storedWidth,
    restoredWidth: restoredSeparator?.getAttribute('aria-valuenow'),
    navigationPaneWidth: container.querySelector<HTMLDivElement>(
      '.resizable-columns-first-pane',
    )?.style.flexBasis,
  })

  expect(snapshot()).toEqual({
    resizedWidth: '290',
    storedWidth: '290',
    restoredWidth: '290',
    navigationPaneWidth: '290px',
  })
})

it('keeps the crit tab available on mobile without changing the desktop layout', () => {
  selectFromUrl('session-review')
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      {
        ...session('session-review', 'Review the retry policy', 'later'),
        kind: 'Review',
        isWaitingForCritReview: true,
        critUrl: 'http://127.0.0.1:5000/review/sample',
      },
    ],
  })
  act(() => {
    container.querySelector<HTMLButtonElement>('[data-session-row]')?.click()
  })
  clickButton('.session-info-dots')
  clickButton('#session-view-tab-crit')
  const desktopIframeCount = container.querySelectorAll('iframe').length
  const desktopResizers = Array.from(
    container.querySelectorAll<HTMLElement>('[role="separator"]'),
    (separator) => separator.getAttribute('aria-label'),
  )
  act(() => {
    setMobileViewport(true)
  })
  clickButton('[data-session-row]')
  clickButton('#session-view-tab-crit')

  const snapshot = () => ({
    guidance: container.querySelector('.mobile-review-note')?.textContent,
    iframeCount: container.querySelectorAll('iframe').length,
    infoButtonCount: container.querySelectorAll('.session-heading-info-button')
      .length,
    resizerCount: container.querySelectorAll('[role="separator"]').length,
    desktopIframeCount,
    desktopResizers,
  })
  expect(snapshot()).toEqual({
    guidance: undefined,
    iframeCount: 1,
    infoButtonCount: 1,
    resizerCount: 0,
    desktopIframeCount: 1,
    desktopResizers: [
      'Resize navigation and content',
      'Resize session list and conversation',
    ],
  })
})

it('updates the crit frame when keyboard navigation selects another review', () => {
  selectFromUrl('session-review-first')
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      {
        ...session('session-review-first', 'First review', 'later'),
        kind: 'Review',
        isWaitingForCritReview: true,
        critUrl: 'https://example.test/review/first',
      },
      {
        ...session('session-review-second', 'Second review', 'later'),
        kind: 'Review',
        isWaitingForCritReview: true,
        critUrl: 'https://example.test/review/second',
      },
    ],
  })
  act(() => {
    container.querySelector<HTMLButtonElement>('[data-session-row]')?.click()
  })
  clickButton('.session-info-dots')
  clickButton('#session-view-tab-crit')
  const firstSrc = container
    .querySelector<HTMLIFrameElement>('.web-ui-pane iframe')
    ?.getAttribute('src')
  act(() => {
    dispatchKey(window, 'j')
  })
  clickButton('#session-view-tab-crit')

  const snapshot = () => ({
    firstSrc,
    secondSrc: container
      .querySelector<HTMLIFrameElement>('.web-ui-pane iframe')
      ?.getAttribute('src'),
    selectedTitle: readSelectedTitle(),
    panelOpen: container
      .querySelector('.session-info-dots')
      ?.getAttribute('aria-expanded'),
  })
  expect(snapshot()).toEqual({
    firstSrc: 'https://example.test/review/first',
    secondSrc: 'https://example.test/review/second',
    selectedTitle: 'Second review',
    panelOpen: 'true',
  })
})

it('keeps the Inbox open while the session info is shown', () => {
  container.style.width = '1000px'
  container.style.height = '900px'
  selectFromUrl('session-review')
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-review', 'Review the retry policy', 'later')],
  })
  act(() => {
    container.querySelector<HTMLButtonElement>('[data-session-row]')?.click()
  })
  const dots = container.querySelector<HTMLButtonElement>('.session-info-dots')

  act(() => {
    dots?.focus()
    dots?.click()
  })
  const open = {
    inboxList: container.querySelector('.inbox-view') !== null,
    focused: document.activeElement?.className,
  }
  act(() => {
    dispatchKey(window, '.', { metaKey: true })
  })

  const snapshot = () => ({
    open,
    closed: {
      column: container.querySelector('.session-info') !== null,
      focusReturned: document.activeElement === dots,
    },
  })
  expect(snapshot()).toEqual({
    open: { inboxList: true, focused: 'session-info' },
    closed: { column: false, focusReturned: true },
  })
})

it.each([
  {
    name: 'returns a pinned column to the dots',
    wide: true,
    fullScreen: false,
    before: { dots: false, shown: true, saved: 'true' },
    after: { dots: true, shown: false, saved: 'false' },
  },
  {
    name: 'opens the column a narrow window keeps unpinned',
    wide: false,
    fullScreen: false,
    before: { dots: true, shown: false, saved: 'true' },
    after: { dots: true, shown: true, saved: 'true' },
  },
  {
    name: 'leaves a column a full screen web UI hides pinned',
    wide: true,
    fullScreen: true,
    before: { dots: false, shown: true, saved: 'true' },
    after: { dots: false, shown: true, saved: 'true' },
  },
])('$name by ⌘.', ({ wide, fullScreen, before, after }) => {
  wideViewportMatches = wide
  window.localStorage.setItem('agent-watch:session-info-pinned', 'true')
  selectFromUrl('session-review')
  renderApp()
  if (fullScreen) {
    // Stands in for the full screen web UI, which the shortcut looks for.
    // Appended after the first render, which empties the container.
    const webUi = document.createElement('div')
    webUi.className = 'web-ui-pane'
    webUi.dataset['fullScreen'] = 'true'
    container.append(webUi)
  }
  publishSessions({
    revision: 1,
    sessions: [session('session-review', 'Review the retry policy', 'later')],
  })
  act(() => {
    container.querySelector<HTMLButtonElement>('[data-session-row]')?.click()
  })
  const state = () => ({
    dots: container.querySelector('.session-info-dots') !== null,
    shown:
      container.querySelector('.session-info-overlay:not([hidden])') !== null,
    saved: window.localStorage.getItem('agent-watch:session-info-pinned'),
  })
  const pressedFrom = state()
  act(() => {
    dispatchKey(window, '.', { metaKey: true })
  })

  const snapshot = () => ({ before: pressedFrom, after: state() })
  expect(snapshot()).toEqual({ before, after })
  window.localStorage.removeItem('agent-watch:session-info-pinned')
})

it('opens the session info by keyboard after moving with j', () => {
  selectFromUrl('session-review')
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      {
        ...session('session-review', 'Review the retry policy', 'later'),
        kind: 'Review',
        isWaitingForCritReview: true,
        critUrl: 'https://example.test/review',
      },
      session('session-next', 'Next session', 'later'),
    ],
  })
  act(() => {
    container.querySelector<HTMLButtonElement>('[data-session-row]')?.click()
  })

  let moveEvent: KeyboardEvent | undefined
  let panelEvent: KeyboardEvent | undefined
  act(() => {
    moveEvent = dispatchKey(window, 'j')
  })
  const afterMove = readSelectedTitle()
  act(() => {
    container.querySelector<HTMLButtonElement>('[data-session-row]')?.click()
    panelEvent = dispatchKey(window, '.', { metaKey: true })
  })

  const snapshot = () => ({
    afterMove,
    panelOpen: container
      .querySelector('.session-info-dots')
      ?.getAttribute('aria-expanded'),
    focusMovedToColumn:
      document.activeElement === container.querySelector('.session-info'),
    prevented: [moveEvent?.defaultPrevented, panelEvent?.defaultPrevented],
  })
  expect(snapshot()).toEqual({
    afterMove: 'Next session',
    panelOpen: 'true',
    focusMovedToColumn: true,
    prevented: [true, true],
  })
})

it('keeps the phone session info available when a Review session has no crit URL', () => {
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      {
        ...session('session-review', 'Review the retry policy'),
        kind: 'Review',
      },
    ],
  })
  act(() => {
    setMobileViewport(true)
  })
  openConversationFromItem()

  const snapshot = () => ({
    guidance: container.querySelector('.mobile-review-note')?.textContent,
    iframeCount: container.querySelectorAll('iframe').length,
    infoButtonCount: container.querySelectorAll('.session-heading-info-button')
      .length,
  })
  expect(snapshot()).toEqual({
    guidance: undefined,
    iframeCount: 0,
    infoButtonCount: 1,
  })
})

it('ignores desktop keyboard shortcuts at the mobile breakpoint', () => {
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-a', 'First session'),
      session('session-b', 'Second session'),
    ],
  })
  act(() => {
    setMobileViewport(true)
  })
  act(() => {
    dispatchKey(window, 'j')
    dispatchKey(window, 'l')
  })

  const snapshot = () => ({
    selectedTitle: readSelectedTitle(),
    laterMenuCount: container.querySelectorAll(
      '.later-menu, .later-menu--mobile',
    ).length,
  })
  expect(snapshot()).toEqual({
    selectedTitle: 'First session',
    laterMenuCount: 0,
  })
})

it('resizes the mobile shell with the visual viewport', () => {
  const visualViewport = window.visualViewport
  if (visualViewport === null) {
    throw new Error('Expected a visual viewport')
  }
  let viewportHeight = 800
  let viewportTop = 0
  vi.spyOn(visualViewport, 'height', 'get').mockImplementation(
    () => viewportHeight,
  )
  vi.spyOn(visualViewport, 'offsetTop', 'get').mockImplementation(
    () => viewportTop,
  )
  renderApp()
  act(() => {
    setMobileViewport(true)
  })
  const initialViewport = {
    top: document.documentElement.style.getPropertyValue(
      '--mobile-viewport-top',
    ),
    height: document.documentElement.style.getPropertyValue(
      '--mobile-viewport-height',
    ),
  }
  viewportHeight = 420
  act(() => {
    visualViewport.dispatchEvent(new Event('resize'))
  })
  const resizedHeight = document.documentElement.style.getPropertyValue(
    '--mobile-viewport-height',
  )
  viewportTop = 180
  act(() => {
    visualViewport.dispatchEvent(new Event('scroll'))
  })

  const snapshot = () => ({
    initialViewport,
    resizedHeight,
    scrolledViewport: {
      top: document.documentElement.style.getPropertyValue(
        '--mobile-viewport-top',
      ),
      height: document.documentElement.style.getPropertyValue(
        '--mobile-viewport-height',
      ),
    },
  })
  expect(snapshot()).toEqual({
    initialViewport: { top: '0px', height: '800px' },
    resizedHeight: '420px',
    scrolledViewport: { top: '180px', height: '420px' },
  })
})

it('resets the mobile viewport after an editable element loses focus', () => {
  const visualViewport = window.visualViewport
  if (visualViewport === null) {
    throw new Error('Expected a visual viewport')
  }
  let viewportHeight = 420
  let viewportTop = 180
  let scrollY = 320
  let focusOutFrame: FrameRequestCallback | null = null
  const requestAnimationFrame = vi
    .spyOn(window, 'requestAnimationFrame')
    .mockImplementation((callback) => {
      focusOutFrame = callback
      return 1
    })
  vi.spyOn(visualViewport, 'height', 'get').mockImplementation(
    () => viewportHeight,
  )
  vi.spyOn(visualViewport, 'offsetTop', 'get').mockImplementation(
    () => viewportTop,
  )
  vi.spyOn(window, 'scrollY', 'get').mockImplementation(() => scrollY)
  const scrollTo = vi.spyOn(window, 'scrollTo').mockImplementation((_x, y) => {
    scrollY = y
  })
  renderApp()
  act(() => {
    setMobileViewport(true)
  })

  const input = document.createElement('textarea')
  const nextInput = document.createElement('input')
  document.body.append(input)
  document.body.append(nextInput)
  const staleViewport = {
    top: document.documentElement.style.getPropertyValue(
      '--mobile-viewport-top',
    ),
    height: document.documentElement.style.getPropertyValue(
      '--mobile-viewport-height',
    ),
  }
  act(() => {
    input.dispatchEvent(
      new FocusEvent('focusout', {
        bubbles: true,
        relatedTarget: nextInput,
      }),
    )
  })
  const focusTransfer = {
    scrollY: window.scrollY,
    scheduledFrames: requestAnimationFrame.mock.calls.length,
    viewport: {
      top: document.documentElement.style.getPropertyValue(
        '--mobile-viewport-top',
      ),
      height: document.documentElement.style.getPropertyValue(
        '--mobile-viewport-height',
      ),
    },
  }
  viewportHeight = 800
  viewportTop = 0
  act(() => {
    input.dispatchEvent(new FocusEvent('focusout', { bubbles: true }))
  })
  act(() => {
    focusOutFrame?.(0)
  })

  const snapshot = () => ({
    staleViewport,
    focusTransfer,
    scrollY: window.scrollY,
    scrollTo: scrollTo.mock.calls,
    viewport: {
      top: document.documentElement.style.getPropertyValue(
        '--mobile-viewport-top',
      ),
      height: document.documentElement.style.getPropertyValue(
        '--mobile-viewport-height',
      ),
    },
  })
  expect(snapshot()).toEqual({
    staleViewport: { top: '180px', height: '420px' },
    focusTransfer: {
      scrollY: 320,
      scheduledFrames: 0,
      viewport: { top: '180px', height: '420px' },
    },
    scrollY: 0,
    scrollTo: [[0, 0]],
    viewport: { top: '0px', height: '800px' },
  })
  input.remove()
  nextInput.remove()
})

it('opens Later for the session shown in a mobile conversation', async () => {
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockImplementation(mockSessionActionFetch)
  vi.stubGlobal('fetch', fetchMock)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-mobile', 'Reply to the question')],
  })
  act(() => {
    setMobileViewport(true)
  })
  openConversationFromItem()
  const conversationState = () => ({
    screen: container
      .querySelector('.agent-watch-shell')
      ?.getAttribute('data-mobile-screen'),
    url: window.location.search,
  })
  const initialConversationState = conversationState()
  await clickMobileSessionAction('Later')
  await act(async () => {
    await flushAsyncState()
  })

  const snapshot = () => ({
    initialConversationState,
    menuTitle: container.querySelector('.later-menu-mobile-session-title')
      ?.textContent,
    menuLabel: container
      .querySelector('.later-menu--mobile')
      ?.getAttribute('aria-label'),
    menuRole: container
      .querySelector('.later-menu--mobile')
      ?.getAttribute('role'),
  })
  expect(snapshot()).toEqual({
    initialConversationState: {
      screen: 'conversation',
      url: '?session=session-mobile&screen=conversation',
    },
    menuTitle: 'Reply to the question',
    menuLabel: 'Later',
    menuRole: 'dialog',
  })
})

it('closes the mobile Later menu with Escape', async () => {
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockImplementation(mockSessionActionFetch)
  vi.stubGlobal('fetch', fetchMock)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-mobile', 'Reply to the question')],
  })
  act(() => {
    setMobileViewport(true)
  })
  openConversationFromItem()
  await clickMobileSessionAction('Later')
  await act(async () => {
    await flushAsyncState()
  })
  let escapeEvent: KeyboardEvent | undefined
  act(() => {
    escapeEvent = dispatchKey(window, 'Escape')
  })

  const snapshot = () => ({
    menuCount: container.querySelectorAll('.later-menu--mobile').length,
    escapePrevented: escapeEvent?.defaultPrevented,
  })
  expect(snapshot()).toEqual({ menuCount: 0, escapePrevented: true })
})

it('returns to the Inbox after submitting Later for a mobile conversation', async () => {
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockImplementation(mockSessionActionFetch)
  vi.stubGlobal('fetch', fetchMock)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-a', 'Reply to the question'),
      session('session-b', 'Review another change'),
    ],
  })
  act(() => {
    setMobileViewport(true)
  })
  openConversationFromItem()
  await clickMobileSessionAction('Later')
  await act(async () => {
    await flushAsyncState()
  })
  act(() => {
    container
      .querySelector<HTMLButtonElement>(
        '.later-menu-option:not(.later-menu-reset)',
      )
      ?.click()
  })
  await act(async () => {
    await flushAsyncState()
  })
  publishSessions({
    revision: 2,
    sessions: [
      {
        ...session('session-a', 'Reply to the question', 'later'),
        categoryWhenNotLater: 'needs_action',
        laterUntil: '2030-03-04T16:00:00Z',
      },
      session('session-b', 'Review another change'),
    ],
  })

  const snapshot = () => ({
    screen: container
      .querySelector('.agent-watch-shell')
      ?.getAttribute('data-mobile-screen'),
    conversationTitle:
      container.querySelector('.conversation-pane h1')?.textContent ?? null,
    inboxSelection: readSelectedTitle(),
    laterRequest: fetchMock.mock.calls
      .filter(
        ([input]) => requestUrl(input) === '/api/sessions/session-a/later',
      )
      .map(([input, init]) => [requestUrl(input), init]),
  })
  expect(snapshot()).toEqual({
    screen: 'inbox',
    conversationTitle: null,
    inboxSelection: 'Review another change',
    laterRequest: [
      [
        '/api/sessions/session-a/later',
        {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: '{"preset":"one_hour","expectedDeadline":"2030-03-04T16:00:00Z"}',
        },
      ],
    ],
  })
})

it('skips the folded Later sessions when selecting after a mobile Later', async () => {
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockImplementation(mockSessionActionFetch)
  vi.stubGlobal('fetch', fetchMock)
  renderMobileApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-a', 'Reply to the question'),
      session('session-b', 'Wait for the build', 'later'),
    ],
  })
  clickButton('.later-collapsed-row')
  openConversationFromItem('.inbox-item-group [data-session-row]')
  await clickMobileSessionAction('Later')
  await act(async () => {
    await flushAsyncState()
  })
  clickButton('.later-menu-option:not(.later-menu-reset)')
  await act(async () => {
    await flushAsyncState()
  })

  expect(new URLSearchParams(window.location.search).get('session')).toEqual(
    null,
  )
})

it('selects the next mobile Inbox session in the active project order after Later', async () => {
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockImplementation(mockSessionActionFetch)
  vi.stubGlobal('fetch', fetchMock)
  window.localStorage.setItem('agent-watch-web:inbox-sort', 'project')
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-alpha', 'Alpha session', 'needs_action', 8, 'alpha'),
      session('session-zeta', 'Zeta session', 'needs_action', 8, 'zeta'),
      session('session-beta', 'Beta session', 'needs_action', 8, 'beta'),
    ],
  })
  act(() => {
    setMobileViewport(true)
  })
  openConversationFromItem()
  await clickMobileSessionAction('Later')
  await act(async () => {
    await flushAsyncState()
  })
  act(() => {
    container
      .querySelector<HTMLButtonElement>(
        '.later-menu-option:not(.later-menu-reset)',
      )
      ?.click()
  })
  await act(async () => {
    await flushAsyncState()
  })
  publishSessions({
    revision: 2,
    sessions: [
      {
        ...session('session-alpha', 'Alpha session', 'later', 8, 'alpha'),
        categoryWhenNotLater: 'needs_action',
        laterUntil: '2030-03-04T16:00:00Z',
      },
      session('session-zeta', 'Zeta session', 'needs_action', 8, 'zeta'),
      session('session-beta', 'Beta session', 'needs_action', 8, 'beta'),
    ],
  })

  const snapshot = () => ({
    selectedTitle: readSelectedTitle(),
    laterRequest: fetchMock.mock.calls
      .filter(
        ([input]) => requestUrl(input) === '/api/sessions/session-alpha/later',
      )
      .map(([input, init]) => [requestUrl(input), init]),
  })
  expect(snapshot()).toEqual({
    selectedTitle: 'Beta session',
    laterRequest: [
      [
        '/api/sessions/session-alpha/later',
        {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: '{"preset":"one_hour","expectedDeadline":"2030-03-04T16:00:00Z"}',
        },
      ],
    ],
  })
})

it('returns to the Inbox when the mobile conversation disappears from the feed', () => {
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-a', 'Reply to the question'),
      session('session-b', 'Review another change'),
    ],
  })
  act(() => {
    setMobileViewport(true)
  })
  openConversationFromItem()

  publishSessions({
    revision: 2,
    sessions: [session('session-b', 'Review another change')],
  })

  const snapshot = () => ({
    screen: container
      .querySelector('.agent-watch-shell')
      ?.getAttribute('data-mobile-screen'),
    conversationTitle:
      container.querySelector('.conversation-pane h1')?.textContent ?? null,
    inboxSelection: readSelectedTitle(),
  })
  expect(snapshot()).toEqual({
    screen: 'inbox',
    conversationTitle: null,
    inboxSelection: 'Review another change',
  })
})

it('keeps the desktop Later summary hidden when empty and restores its markers', () => {
  renderApp()
  publishSessions({ revision: 1, sessions: [] })
  const emptySummary =
    container.querySelector('.later-next-return')?.textContent
  publishSessions({
    revision: 2,
    sessions: [session('session-later', 'Wait for the build', 'later')],
  })
  const collapsedLabel = container
    .querySelector('.later-next-return')
    ?.textContent.trim()
  act(() => {
    container.querySelector<HTMLButtonElement>('.later-collapsed-row')?.click()
  })
  const expandedLabel = container
    .querySelector('.later-next-return')
    ?.textContent.trim()

  const snapshot = () => ({ emptySummary, collapsedLabel, expandedLabel })
  expect(snapshot()).toEqual({
    emptySummary: undefined,
    collapsedLabel: 'Next activity ▸',
    expandedLabel: 'Next activity ▾',
  })
})

it('keeps Later and Done collapsed until opened on mobile', () => {
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-needs-action', 'Reply to the question'),
      session('session-later', 'Wait for the build', 'later'),
      session('session-progress', 'Update the client', 'in_progress'),
      session('session-done', 'Document the change', 'done'),
    ],
  })
  act(() => {
    setMobileViewport(true)
  })

  const visibleTitles = () =>
    Array.from(
      container.querySelectorAll<HTMLElement>(
        '.inbox-view [data-session-row] :is(.inbox-item-title, .session-title)',
      ),
      (element) => element.textContent,
    )
  const initiallyVisible = visibleTitles()
  act(() => {
    container.querySelector<HTMLButtonElement>('.later-collapsed-row')?.click()
  })
  const afterLater = visibleTitles()
  act(() => {
    container.querySelector<HTMLButtonElement>('.done-toggle')?.click()
  })
  const afterDone = visibleTitles()

  const snapshot = () => ({
    initiallyVisible,
    afterLater,
    afterDone,
  })
  expect(snapshot()).toEqual({
    initiallyVisible: ['Reply to the question'],
    afterLater: ['Reply to the question', 'Wait for the build'],
    afterDone: [
      'Reply to the question',
      'Wait for the build',
      'Document the change',
    ],
  })
})

it('moves the selected App row with j and k and scrolls it into view', () => {
  const scrollIntoView = vi.spyOn(HTMLElement.prototype, 'scrollIntoView')
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-a', 'First session'),
      session('session-b', 'Second session'),
    ],
  })
  scrollIntoView.mockClear()

  let jEvent: KeyboardEvent | null = null
  act(() => {
    jEvent = dispatchKey(window, 'j')
  })
  const afterJ = readSelectedTitle()

  let kEvent: KeyboardEvent | null = null
  act(() => {
    kEvent = dispatchKey(window, 'k')
  })

  const snapshot = () => ({
    afterJ,
    afterK: readSelectedTitle(),
    defaultPrevented: [jEvent?.defaultPrevented, kEvent?.defaultPrevented],
    scrollOptions: scrollIntoView.mock.calls.map(([options]) => options),
  })

  expect(snapshot()).toEqual({
    afterJ: 'Second session',
    afterK: 'First session',
    defaultPrevented: [true, true],
    scrollOptions: [{ block: 'nearest' }, { block: 'nearest' }],
  })
})

it('opens the new-session form with c when no field has focus', () => {
  renderApp()

  let shortcutEvent: KeyboardEvent | null = null
  act(() => {
    shortcutEvent = dispatchKey(window, 'c')
  })
  const search = container.querySelector<HTMLInputElement>(
    '.new-session-view input[role="combobox"]',
  )

  let typingEvent: KeyboardEvent | null = null
  if (search !== null) {
    act(() => {
      typingEvent = dispatchKey(search, 'c')
    })
  }

  const snapshot = () => ({
    openedPicker: container.querySelector('.new-session-picker') !== null,
    openedForm: container.querySelector('.new-session-view') !== null,
    shortcutPrevented: shortcutEvent?.defaultPrevented,
    searchRendered: search !== null,
    typingPrevented: typingEvent?.defaultPrevented ?? null,
  })
  expect(snapshot()).toEqual({
    openedPicker: false,
    openedForm: true,
    shortcutPrevented: true,
    searchRendered: true,
    typingPrevented: false,
  })
})

it('opens the new-session form with Cmd+N when no field has focus', () => {
  renderApp()

  let shortcutEvent: KeyboardEvent | null = null
  act(() => {
    shortcutEvent = dispatchKey(window, 'n', { metaKey: true })
  })

  const snapshot = () => ({
    openedForm: container.querySelector('.new-session-view') !== null,
    shortcutPrevented: shortcutEvent?.defaultPrevented,
  })
  expect(snapshot()).toEqual({ openedForm: true, shortcutPrevented: true })
})

it('opens the new-session form with Cmd+N from the reply field and keeps both drafts', async () => {
  mockComposerActions(true)
  const storedNewSessionDraft = encodeNewSessionDraft(
    {
      ...emptyNewSessionDraftFields(),
      directory: exampleLaunchDirectory,
      initialMessage: 'Keep this launch draft',
    },
    '2026-05-06T12:03:00.000Z',
  )
  window.localStorage.setItem(
    NEW_SESSION_DRAFT_STORAGE_KEY,
    storedNewSessionDraft,
  )
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-draft', 'Draft session')],
  })
  await waitForComposerActions()
  const reply = container.querySelector<HTMLTextAreaElement>(
    '.conversation-composer textarea',
  )
  if (reply === null) throw new Error('Reply field was not rendered')
  await act(async () => {
    await userEvent.fill(reply, 'Keep this reply draft')
  })

  let shortcutEvent: KeyboardEvent | null = null
  act(() => {
    shortcutEvent = dispatchKey(reply, 'n', { metaKey: true })
  })

  const snapshot = () => ({
    composerDraft: window.localStorage.getItem(
      'agent-watch-web:composer-draft:session-draft',
    ),
    newSessionDraft: window.localStorage.getItem(NEW_SESSION_DRAFT_STORAGE_KEY),
    openedForm: container.querySelector('.new-session-view') !== null,
    shortcutPrevented: shortcutEvent?.defaultPrevented,
  })
  expect(snapshot()).toEqual({
    composerDraft: 'Keep this reply draft',
    newSessionDraft: storedNewSessionDraft,
    openedForm: true,
    shortcutPrevented: true,
  })
})

it('keeps the open new-session form and its focus when Cmd+N is pressed again', async () => {
  window.history.replaceState(null, '', '/?newSession=form')
  renderApp()
  const search = container.querySelector<HTMLInputElement>(
    '.new-session-view input[role="combobox"]',
  )
  if (search === null) throw new Error('New-session search was not rendered')
  await act(async () => {
    await userEvent.type(search, 'existing search')
  })

  let shortcutEvent: KeyboardEvent | null = null
  act(() => {
    shortcutEvent = dispatchKey(search, 'n', { metaKey: true })
  })

  const snapshot = () => ({
    focused: document.activeElement === search,
    openedForm: container.querySelector('.new-session-view') !== null,
    searchValue: search.value,
    shortcutPrevented: shortcutEvent?.defaultPrevented,
  })
  expect(snapshot()).toEqual({
    focused: true,
    openedForm: true,
    searchValue: 'existing search',
    shortcutPrevented: true,
  })
})

it('leaves a modal and its focused input unchanged when Cmd+N is pressed', () => {
  renderApp()
  const modal = document.createElement('div')
  modal.setAttribute('aria-modal', 'true')
  const input = document.createElement('input')
  input.value = 'unfinished dialog input'
  modal.append(input)
  container.append(modal)
  input.focus()

  let shortcutEvent: KeyboardEvent | null = null
  act(() => {
    shortcutEvent = dispatchKey(input, 'n', { metaKey: true })
  })

  const snapshot = () => ({
    focused: document.activeElement === input,
    inputValue: input.value,
    modalOpen: modal.isConnected,
    openedForm: container.querySelector('.new-session-view') !== null,
    shortcutPrevented: shortcutEvent?.defaultPrevented,
  })
  expect(snapshot()).toEqual({
    focused: true,
    inputValue: 'unfinished dialog input',
    modalOpen: true,
    openedForm: false,
    shortcutPrevented: false,
  })
})

it('leaves the Later menu open when Cmd+N is pressed', async () => {
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-later', 'Later session')],
  })
  await act(async () => {
    dispatchKey(window, 'l')
    await flushAsyncState()
  })

  let shortcutEvent: KeyboardEvent | null = null
  act(() => {
    shortcutEvent = dispatchKey(window, 'n', { metaKey: true })
  })

  const snapshot = () => ({
    laterMenuOpen: document.querySelector('.later-menu') !== null,
    openedForm: container.querySelector('.new-session-view') !== null,
    shortcutPrevented: shortcutEvent?.defaultPrevented,
  })
  expect(snapshot()).toEqual({
    laterMenuOpen: true,
    openedForm: false,
    shortcutPrevented: false,
  })
})

it.each([
  {
    name: 'Cmd+N in the phone layout',
    isMobile: true,
    isComposing: false,
    shiftKey: false,
    ctrlKey: false,
    altKey: false,
  },
  {
    name: 'Cmd+N during an IME composition',
    isMobile: false,
    isComposing: true,
    shiftKey: false,
    ctrlKey: false,
    altKey: false,
  },
  {
    name: 'Cmd+Shift+N',
    isMobile: false,
    isComposing: false,
    shiftKey: true,
    ctrlKey: false,
    altKey: false,
  },
  {
    name: 'Cmd+Ctrl+N',
    isMobile: false,
    isComposing: false,
    shiftKey: false,
    ctrlKey: true,
    altKey: false,
  },
  {
    name: 'Cmd+Option+N',
    isMobile: false,
    isComposing: false,
    shiftKey: false,
    ctrlKey: false,
    altKey: true,
  },
])(
  'does not open the new-session form with $name',
  ({ isMobile, isComposing, shiftKey, ctrlKey, altKey }) => {
    if (isMobile) renderMobileApp()
    else renderApp()

    let shortcutEvent: KeyboardEvent | null = null
    act(() => {
      shortcutEvent = dispatchKey(window, 'n', {
        altKey,
        ctrlKey,
        isComposing,
        metaKey: true,
        shiftKey,
      })
    })

    const snapshot = () => ({
      openedForm: container.querySelector('.new-session-view') !== null,
      shortcutPrevented: shortcutEvent?.defaultPrevented,
    })
    expect(snapshot()).toEqual({
      openedForm: false,
      shortcutPrevented: false,
    })
  },
)

it('limits keyboard navigation to sessions matching the Inbox filters', () => {
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session(
        'session-sample',
        'Sample project session',
        'needs_action',
        8,
        'sample project',
      ),
      session(
        'session-worker',
        'Worker project session',
        'needs_action',
        8,
        'worker',
      ),
    ],
  })
  applyInboxFilter('project:worker')

  act(() => {
    dispatchKey(window, 'j')
  })

  expect(readSelectedTitle()).toEqual('Worker project session')
})

it('opens the command palette with Ctrl-K on other platforms', () => {
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-a', 'Review the retry policy')],
  })
  act(() => {
    container.querySelector<HTMLButtonElement>('.inbox-filter-open')?.click()
  })
  const filterInput = container.querySelector<HTMLInputElement>(
    '[aria-label="Inbox filter query"]',
  )
  if (filterInput === null)
    throw new Error('Inbox filter input was not rendered')

  act(() => {
    dispatchKey(filterInput, 'k', { ctrlKey: true })
  })
  const opened = container.querySelector('[aria-label="Jump to"]') !== null
  const paletteInput = container.querySelector<HTMLInputElement>(
    '[aria-label="Jump to a session, tq task or project, or type > for commands"]',
  )
  if (paletteInput === null) throw new Error('Palette input was not rendered')
  act(() => {
    dispatchKey(paletteInput, 'Escape')
  })

  const snapshot = () => ({
    opened,
    paletteClosed: container.querySelector('[aria-label="Jump to"]') === null,
    filterStillOpen:
      container.querySelector('[aria-label="Filter inbox"]') !== null,
  })
  expect(snapshot()).toEqual({
    opened: true,
    paletteClosed: true,
    filterStillOpen: true,
  })
})

it('leaves Ctrl-K available to a focused field on macOS', () => {
  setPlatform('MacIntel')
  renderApp()
  act(() => {
    container.querySelector<HTMLButtonElement>('.inbox-filter-open')?.click()
  })
  const filterInput = container.querySelector<HTMLInputElement>(
    '[aria-label="Inbox filter query"]',
  )
  if (filterInput === null)
    throw new Error('Inbox filter input was not rendered')

  let defaultPrevented = false
  act(() => {
    defaultPrevented = dispatchKey(filterInput, 'k', {
      ctrlKey: true,
    }).defaultPrevented
  })

  const snapshot = () => ({
    paletteOpen: container.querySelector('[aria-label="Jump to"]') !== null,
    defaultPrevented,
    focusedInput: document.activeElement?.getAttribute('aria-label'),
  })
  expect(snapshot()).toEqual({
    paletteOpen: false,
    defaultPrevented: false,
    focusedInput: 'Inbox filter query',
  })
})

it('opens the command palette with Cmd-K on macOS', () => {
  setPlatform('MacIntel')
  renderApp()
  act(() => {
    dispatchKey(window, 'k', { metaKey: true })
  })

  expect(container.querySelector('[aria-label="Jump to"]') !== null).toEqual(
    true,
  )
})

it('opens the command palette from the navigation shortcut', async () => {
  setPlatform('MacIntel')
  renderApp()
  const shortcut = container.querySelector<HTMLButtonElement>(
    '[aria-label="Jump to with Command K"]',
  )
  if (shortcut === null) throw new Error('Navigation shortcut was not rendered')

  await act(async () => {
    await userEvent.click(shortcut)
  })

  const snapshot = () => ({
    dialogRole:
      container.querySelector('[aria-label="Jump to"]')?.getAttribute('role') ??
      null,
    focusedInput: document.activeElement?.getAttribute('aria-label') ?? null,
  })
  expect(snapshot()).toEqual({
    dialogRole: 'dialog',
    focusedInput:
      'Jump to a session, tq task or project, or type > for commands',
  })
})

it('opens the mobile navigation from the Inbox header', () => {
  renderMobileApp()

  clickButton('[aria-label="Open navigation"]')

  const snapshot = () => ({
    drawerOpen:
      container.querySelector<HTMLDialogElement>(
        '[aria-label="Mobile navigation"]',
      )?.open ?? false,
    shortcutLabel: container.querySelector('.agent-watch-command-key span')
      ?.textContent,
  })
  expect(snapshot()).toEqual({
    drawerOpen: true,
    shortcutLabel: undefined,
  })
})

it('opens mobile navigation from the conversation header', () => {
  renderMobileApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-a', 'A sample conversation')],
  })
  openConversationFromItem()
  clickButton('.mobile-conversation-nav-toggle')

  const snapshot = () => ({
    drawerOpen:
      container.querySelector<HTMLDialogElement>(
        '[aria-label="Mobile navigation"]',
      )?.open ?? false,
    expanded: container
      .querySelector<HTMLButtonElement>('.mobile-conversation-nav-toggle')
      ?.getAttribute('aria-expanded'),
    conversationVisible:
      container.querySelector('.conversation-pane[data-mobile="true"]') !==
      null,
  })
  expect(snapshot()).toEqual({
    drawerOpen: true,
    expanded: 'true',
    conversationVisible: true,
  })
})

it('returns to Inbox after selecting Inbox from a mobile conversation', () => {
  renderMobileApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-a', 'A sample conversation')],
  })
  openConversationFromItem()
  clickButton('.mobile-conversation-nav-toggle')
  clickButton('.mobile-nav-drawer .view-switch-button[aria-pressed="true"]')

  const snapshot = () => ({
    conversationVisible:
      container.querySelector('.conversation-pane[data-mobile="true"]') !==
      null,
    drawerOpen:
      container.querySelector<HTMLDialogElement>('.mobile-nav-drawer')?.open ??
      false,
    visibleTitles: readSessionTitles(),
  })
  expect(snapshot()).toEqual({
    conversationVisible: false,
    drawerOpen: false,
    visibleTitles: ['A sample conversation'],
  })
})

it('returns focus to the navigation button after closing a mobile conversation drawer', async () => {
  renderMobileApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-a', 'A sample conversation')],
  })
  openConversationFromItem()
  const navigationButton = container.querySelector<HTMLButtonElement>(
    '.mobile-conversation-nav-toggle',
  )
  if (navigationButton === null) {
    throw new Error('The conversation navigation button was not rendered')
  }
  await act(async () => {
    await userEvent.click(navigationButton)
    await userEvent.keyboard('{Escape}')
  })

  expect(document.activeElement === navigationButton).toEqual(true)
})

it('opens the command palette from the Inbox header', async () => {
  renderMobileApp()
  const paletteButton = container.querySelector<HTMLButtonElement>(
    '.mobile-inbox-brand [aria-label="Open command palette"]',
  )
  if (paletteButton === null) {
    throw new Error('Mobile header palette button was not rendered')
  }

  await act(async () => {
    await userEvent.click(paletteButton)
  })

  expect(container.querySelector('[aria-label="Jump to"]') !== null).toEqual(
    true,
  )
})

it('omits the command palette action from the mobile navigation', () => {
  renderMobileApp()
  clickButton('[aria-label="Open navigation"]')

  const snapshot = () => ({
    paletteActionVisible:
      container.querySelector(
        '.mobile-nav-drawer [aria-label="Open command palette"]',
      ) !== null,
    drawerOpen:
      container.querySelector<HTMLDialogElement>('.mobile-nav-drawer')?.open ??
      false,
  })
  expect(snapshot()).toEqual({ paletteActionVisible: false, drawerOpen: true })
})

it('closes the mobile navigation with Escape', async () => {
  renderMobileApp()
  clickButton('[aria-label="Open navigation"]')
  const drawer =
    container.querySelector<HTMLDialogElement>('.mobile-nav-drawer')
  if (drawer === null) throw new Error('Mobile navigation was not rendered')
  const opened = drawer.open
  await act(async () => userEvent.keyboard('{Escape}'))

  const snapshot = () => ({ opened, closed: drawer.open })
  expect(snapshot()).toEqual({ opened: true, closed: false })
})

it('closes the mobile navigation when its backdrop is clicked', async () => {
  renderMobileApp()
  clickButton('[aria-label="Open navigation"]')
  const drawer =
    container.querySelector<HTMLDialogElement>('.mobile-nav-drawer')
  if (drawer === null) throw new Error('Mobile navigation was not rendered')
  await act(async () => {
    await userEvent.click(document.body, { position: { x: 400, y: 200 } })
  })

  expect(drawer.open).toEqual(false)
})

it('closes the mobile navigation after opening a session from its repository', () => {
  renderMobileApp()
  publishSessions({
    revision: 1,
    sessions: projectSessions(),
  })
  clickButton('[aria-label="Open navigation"]')
  act(() => {
    container
      .querySelector<HTMLButtonElement>(
        '.repository-nav .nav-row-button:has([title="Prepare a launch checklist"])',
      )
      ?.click()
  })

  const snapshot = () => ({
    drawerClosed:
      container.querySelector<HTMLDialogElement>('.mobile-nav-drawer')?.open !==
      true,
    screen: container
      .querySelector('.agent-watch-shell')
      ?.getAttribute('data-mobile-screen'),
    title: container.querySelector('.conversation-pane h1')?.textContent,
  })
  expect(snapshot()).toEqual({
    drawerClosed: true,
    screen: 'conversation',
    title: 'Prepare a launch checklist',
  })
})

it('shows Ctrl-K in the navigation on other platforms', () => {
  renderApp()
  const shortcut = container.querySelector<HTMLButtonElement>(
    '.agent-watch-command-key',
  )
  const snapshot = () => ({
    label: shortcut?.textContent,
    ariaLabel: shortcut?.getAttribute('aria-label'),
  })

  expect(snapshot()).toEqual({
    label: 'Ctrl K',
    ariaLabel: 'Jump to with Control K',
  })
})

it('keeps Inbox filters out of the command palette', async () => {
  setPlatform('MacIntel')
  renderApp()
  publishSessions({ revision: 1, sessions: [] })
  act(() => {
    dispatchKey(window, 'k', { metaKey: true })
  })
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Jump to a session, tq task or project, or type > for commands"]',
  )
  if (input === null) throw new Error('Palette input was not rendered')

  await act(async () => {
    await userEvent.type(input, '>Filter inbox')
  })

  expect(
    container.querySelector('.command-palette-empty')?.textContent,
  ).toEqual('No results found')
})

it('opens a session full width when selected from the palette', async () => {
  setPlatform('MacIntel')
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-palette', 'Distinctive review session')],
  })
  act(() => {
    dispatchKey(window, 'k', { metaKey: true })
  })
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Jump to a session, tq task or project, or type > for commands"]',
  )
  if (input === null) throw new Error('Palette input was not rendered')

  await act(async () => {
    await userEvent.type(input, 'Distinctive review session')
    await userEvent.keyboard('{Enter}')
  })

  const snapshot = () => ({
    view: readActiveView(),
    title: readConversationTitle(),
  })
  expect(snapshot()).toEqual({
    view: '',
    title: 'Distinctive review session',
  })
})

it('returns to the Inbox with Back after opening a mobile new-session form', async () => {
  vi.stubGlobal(
    'fetch',
    createSessionLaunchFetcher(jsonResponse({ launchId: 'launch-fixture' })),
  )
  renderMobileApp()
  publishSessions({ revision: 1, sessions: [] })

  clickButton('[aria-label="New session"]')
  await waitForDirectoryResults()

  const openedForm = {
    activeView: readActiveView(),
    newSessionFormOpen: container.querySelector('.new-session-view') !== null,
    mobileScreen: container
      .querySelector('.agent-watch-shell')
      ?.getAttribute('data-mobile-screen'),
  }

  await act(async () => {
    await changeHistory('back')
  })

  const snapshot = () => ({
    openedForm,
    returnedToInbox: {
      activeView: readActiveView(),
      newSessionFormOpen: container.querySelector('.new-session-view') !== null,
      url: window.location.search,
    },
  })
  expect(snapshot()).toEqual({
    openedForm: {
      activeView: 'Inbox',
      newSessionFormOpen: true,
      mobileScreen: 'conversation',
    },
    returnedToInbox: {
      activeView: 'Inbox',
      newSessionFormOpen: false,
      url: '',
    },
  })
})

it('returns to the previous screen after closing a new-session form from Inbox', async () => {
  vi.stubGlobal(
    'fetch',
    createSessionLaunchFetcher(jsonResponse({ launchId: 'launch-fixture' })),
  )
  window.history.replaceState(
    null,
    '',
    '/?session=session-before&screen=conversation',
  )
  renderMobileApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-before', 'Earlier session')],
  })
  clickButton('.mobile-conversation-nav-toggle')
  clickButton('.mobile-nav-drawer .view-switch-button')
  const inboxUrl = window.location.search
  clickButton('[aria-label="New session"]')
  await waitForDirectoryResults()
  const closedForm = waitForPopState()
  clickButton('[aria-label="Back to Inbox"]')
  await act(async () => {
    await closedForm
  })
  const closedFormState = {
    activeView: readActiveView(),
    newSessionFormOpen: container.querySelector('.new-session-view') !== null,
    url: window.location.search,
  }

  await act(async () => {
    await changeHistory('back')
  })

  const snapshot = () => ({
    closedForm: closedFormState,
    previousScreen: {
      mobileScreen: container
        .querySelector('.agent-watch-shell')
        ?.getAttribute('data-mobile-screen'),
      url: window.location.search,
    },
  })
  expect(snapshot()).toEqual({
    closedForm: {
      activeView: 'Inbox',
      newSessionFormOpen: false,
      url: inboxUrl,
    },
    previousScreen: {
      mobileScreen: 'conversation',
      url: '?session=session-before&screen=conversation',
    },
  })
})

it('closes the session info when the new session form opens', async () => {
  vi.stubGlobal(
    'fetch',
    createSessionLaunchFetcher(jsonResponse({ launchId: 'launch-fixture' })),
  )
  selectFromUrl('session-review')
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-review', 'Review the retry policy', 'later')],
  })
  act(() => {
    container.querySelector<HTMLButtonElement>('[data-session-row]')?.click()
  })
  act(() => {
    dispatchKey(window, '.', { metaKey: true })
  })
  const openBefore = container.querySelector('.session-info') !== null

  clickButton('[aria-label="New session"]')
  await waitForDirectoryResults()
  // An earlier test can leave the pointer where the column comes back, which
  // opens it on hover.
  await act(async () => {
    await userEvent.hover(document.body, { position: { x: 1, y: 1 } })
  })
  await act(async () => {
    await changeHistory('back')
  })

  const snapshot = () => ({
    openBefore,
    formOpen: container.querySelector('.new-session-view') !== null,
    openAfter: container.querySelector('.session-info') !== null,
  })
  expect(snapshot()).toEqual({
    openBefore: true,
    formOpen: false,
    openAfter: false,
  })
})

it('clears a directly loaded new-session form without leaving the page', () => {
  window.history.replaceState(null, '', '/?newSession=form')
  renderApp()
  act(() => {
    pressEscapeInNewSessionInput()
  })

  const snapshot = () => ({
    newSessionFormOpen: container.querySelector('.new-session-view') !== null,
    url: window.location.search,
  })
  expect(snapshot()).toEqual({
    newSessionFormOpen: false,
    url: '',
  })
})

it('opens the + screen from the phone palette when the draft has a directory', async () => {
  window.localStorage.setItem(
    NEW_SESSION_DRAFT_STORAGE_KEY,
    encodeNewSessionDraft(
      {
        ...emptyNewSessionDraftFields(),
        directory: exampleLaunchDirectory,
      },
      '2026-05-06T12:03:00.000Z',
    ),
  )
  vi.stubGlobal('fetch', createSessionLaunchFetcher(mockPendingResponse()))
  renderMobileApp()
  publishSessions({ revision: 1, sessions: [] })
  act(() => {
    dispatchKey(window, 'k', { ctrlKey: true })
  })
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Jump to a session, tq task or project, or type > for commands"]',
  )
  if (input === null) throw new Error('Palette input was not rendered')
  await act(async () => {
    await userEvent.type(input, 'New session')
    await userEvent.keyboard('{Enter}{Enter}')
  })

  const snapshot = () => ({
    pickerOpen: container.querySelector('.new-session-picker') !== null,
    directory: container.querySelector('.directory-field-path')?.textContent,
    url: window.location.search,
  })
  expect(snapshot()).toEqual({
    pickerOpen: false,
    directory: 'work/service',
    url: '?newSession=form',
  })
})

it('searches in the phone palette while a launch is pending', async () => {
  window.localStorage.setItem(
    NEW_SESSION_DRAFT_STORAGE_KEY,
    encodeNewSessionDraft(
      {
        ...emptyNewSessionDraftFields(),
        directory: exampleLaunchDirectory,
      },
      '2026-05-06T12:03:00.000Z',
    ),
  )
  vi.stubGlobal('fetch', createSessionLaunchFetcher(mockPendingResponse()))
  window.history.replaceState(null, '', '/?newSession=form')
  renderMobileApp()
  publishSessions({ revision: 1, sessions: [] })
  // A restored directory hides the result rows
  await vi.waitFor(async () => {
    await flushAppUpdates()
    expect(
      container.querySelector<HTMLButtonElement>('[aria-label="Start session"]')
        ?.disabled,
    ).toBe(false)
  })
  await clickButtonAndFlush('[aria-label="Start session"]')
  act(() => {
    dispatchKey(window, 'k', { ctrlKey: true })
  })
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Jump to a session, tq task or project, or type > for commands"]',
  )
  if (input === null) throw new Error('Palette input was not rendered')
  await act(async () => {
    await userEvent.type(input, 'New session')
    await userEvent.keyboard('{Enter}{Enter}')
  })

  const snapshot = () => ({
    searching:
      container.querySelector('.new-session-picker input[role="combobox"]') !==
      null,
    url: window.location.search,
  })
  expect(snapshot()).toEqual({
    searching: true,
    url: '?newSession=palette',
  })
})

it('restores the previous screen when a new-session palette is dismissed with Back', async () => {
  vi.stubGlobal(
    'fetch',
    createSessionLaunchFetcher(jsonResponse({ launchId: 'launch-fixture' })),
  )
  renderMobileApp()
  publishSessions({ revision: 1, sessions: [] })
  act(() => {
    dispatchKey(window, 'k', { ctrlKey: true })
  })
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Jump to a session, tq task or project, or type > for commands"]',
  )
  if (input === null) throw new Error('Palette input was not rendered')
  await act(async () => {
    await userEvent.type(input, 'New session')
    await userEvent.keyboard('{Enter}{Enter}')
  })
  await waitForDirectoryResults()

  const openedPalette = {
    newSessionPickerOpen:
      container.querySelector('.new-session-picker') !== null,
    url: window.location.search,
  }

  await act(async () => {
    await changeHistory('back')
  })

  const dismissedPalette = {
    activeView: readActiveView(),
    newSessionPickerOpen:
      container.querySelector('.new-session-picker') !== null,
    url: window.location.search,
  }

  await act(async () => {
    await changeHistory('forward')
  })

  const snapshot = () => ({
    openedPalette,
    dismissedPalette,
    restoredPalette: {
      activeView: readActiveView(),
      newSessionPickerOpen:
        container.querySelector('.new-session-picker') !== null,
      url: window.location.search,
    },
  })
  expect(snapshot()).toEqual({
    openedPalette: {
      newSessionPickerOpen: true,
      url: '?newSession=palette',
    },
    dismissedPalette: {
      activeView: 'Inbox',
      newSessionPickerOpen: false,
      url: '',
    },
    restoredPalette: {
      activeView: 'Inbox',
      newSessionPickerOpen: true,
      url: '?newSession=palette',
    },
  })
})

it('opens an existing conversation after selecting it from the open new-session form', async () => {
  vi.stubGlobal('fetch', (input: RequestInfo | URL) => {
    const url = requestUrl(input)
    if (url === '/api/directories') {
      return Promise.resolve(
        jsonResponse({ directories: [exampleLaunchDirectory] }),
      )
    }
    if (requestPath(input).endsWith('/actions')) {
      return Promise.resolve(
        jsonResponse({
          message: true,
          answerQuestion: true,
          interrupt: true,
          openInTerminal: true,
          rewind: false,
        }),
      )
    }
    return mockPendingResponse()
  })
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-existing', 'Existing session')],
  })
  clickButton('[aria-label="New session"]')
  await waitForDirectoryResults()
  clickButton('.repository-nav .nav-row-button:has([title="Existing session"])')
  await waitForComposerActions()

  const textarea = container.querySelector<HTMLTextAreaElement>(
    '.conversation-composer textarea',
  )
  const snapshot = () => ({
    newSessionFormOpen: container.querySelector('.new-session-view') !== null,
    conversationOpen: container.querySelector('.conversation-pane') !== null,
    selectedTitle: readConversationTitle(),
    replyFocused: document.activeElement === textarea,
  })
  expect(snapshot()).toEqual({
    newSessionFormOpen: false,
    conversationOpen: true,
    selectedTitle: 'Existing session',
    replyFocused: true,
  })
})

it('opens the session when its launch ID appears in the feed', async () => {
  const fetcher = createSessionLaunchFetcher(
    jsonResponse({ launchId: 'launch-fixture' }),
  )
  vi.stubGlobal('fetch', fetcher)
  window.history.replaceState(null, '', '/?session=session-before')
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-before', 'Previous session')],
  })
  await startNewSessionFromForm()
  publishSessions({
    revision: 2,
    sessions: [
      session('session-before', 'Previous session'),
      {
        ...session('session-launched', 'Created session'),
        launchId: 'launch-fixture',
      },
    ],
  })
  await act(async () => {
    await flushAsyncState()
  })

  const launchedSession = {
    newSessionFormOpen: container.querySelector('.new-session-view') !== null,
    storedDraft: window.localStorage.getItem(NEW_SESSION_DRAFT_STORAGE_KEY),
    selectedTitle: readConversationTitle(),
    selectedId: new URLSearchParams(window.location.search).get('session'),
    toasts: Array.from(
      container.querySelectorAll(
        '.async-action-toast-stack .async-action-item',
      ),
      (toast) => toast.textContent,
    ),
  }

  await act(async () => {
    await changeHistory('back')
  })

  const snapshot = () => ({
    launchedSession,
    returnedToPreviousSession: {
      selectedTitle: readItemTitle(),
      url: window.location.search,
    },
  })
  expect(snapshot()).toEqual({
    launchedSession: {
      newSessionFormOpen: false,
      storedDraft: null,
      selectedTitle: 'Created session',
      selectedId: 'session-launched',
      toasts: [],
    },
    returnedToPreviousSession: {
      selectedTitle: 'Previous session',
      url: '?session=session-before',
    },
  })
})

it('restores the first message and notice after closing and reopening the form', async () => {
  vi.stubGlobal('fetch', createSessionLaunchFetcher(mockPendingResponse()))
  renderApp()
  publishSessions({ revision: 1, sessions: [] })
  clickButton('[aria-label="New session"]')
  await waitForDirectoryResults()
  clickButton('[aria-label="Select directory /Users/example/work/service"]')
  const messageInput = container.querySelector<HTMLTextAreaElement>(
    '.new-session-view textarea',
  )
  if (messageInput === null) {
    throw new Error('First message field was not rendered')
  }
  await act(async () => {
    await userEvent.type(messageInput, 'Continue the unfinished setup.')
  })
  const closedForm = waitForPopState()
  pressEscapeInNewSessionInput()
  await act(async () => {
    await closedForm
  })
  clickButton('[aria-label="New session"]')

  const restoredTime = readNewSessionDraftTime()
  const storedDraft = readStoredNewSessionDraft()
  const restoredMessage = container.querySelector<HTMLTextAreaElement>(
    '.new-session-view textarea',
  )
  const snapshot = () => ({
    directory: container.querySelector('.directory-field-path')?.textContent,
    initialMessage: restoredMessage?.value,
    notice: container.querySelector('.new-session-restored-notice')
      ?.textContent,
    storedDraft,
  })
  expect(snapshot()).toEqual({
    directory: 'work/service',
    initialMessage: 'Continue the unfinished setup.',
    notice: `Restored your draft from ${restoredTime}Clear`,
    storedDraft: {
      version: 2,
      savedAt: '<saved-at>',
      directory: { path: '/Users/example/work/service', source: 'recent' },
      directoryQuery: '',
      engine: 'claude',
      selections: {
        claude: { model: null, effort: null },
        codex: { model: null, effort: null },
      },
      startFrom: { kind: 'no-worktree' },
      vibe: false,
      initialMessage: 'Continue the unfinished setup.',
    },
  })
})

it('restores a draft after switching to another session', async () => {
  vi.stubGlobal('fetch', createSessionLaunchFetcher(mockPendingResponse()))
  window.history.replaceState(null, '', '/?session=session-before')
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-before', 'Previous session')],
  })
  clickButton('[aria-label="New session"]')
  await waitForDirectoryResults()
  clickButton('[aria-label="Select directory /Users/example/work/service"]')
  const messageInput = container.querySelector<HTMLTextAreaElement>(
    '.new-session-view textarea',
  )
  if (messageInput === null) {
    throw new Error('First message field was not rendered')
  }
  await act(async () => {
    await userEvent.type(messageInput, 'Switch back to this draft.')
  })
  clickButton('.repository-nav .nav-row-button:has([title="Previous session"])')
  clickButton('[aria-label="New session"]')

  const restoredTime = readNewSessionDraftTime()
  const restoredMessage = container.querySelector<HTMLTextAreaElement>(
    '.new-session-view textarea',
  )
  const snapshot = () => ({
    directory: container.querySelector('.directory-field-path')?.textContent,
    initialMessage: restoredMessage?.value,
    notice: container.querySelector('.new-session-restored-notice')
      ?.textContent,
  })
  expect(snapshot()).toEqual({
    directory: 'work/service',
    initialMessage: 'Switch back to this draft.',
    notice: `Restored your draft from ${restoredTime}Clear`,
  })
})

it('posts once when Enter is pressed twice before the launch state rerenders', async () => {
  let resolveLaunchResponse: (response: Response) => void = () => undefined
  const launchResponse = new Promise<Response>((resolve) => {
    resolveLaunchResponse = resolve
  })
  const fetcher = createSessionLaunchFetcher(launchResponse)
  vi.stubGlobal('fetch', fetcher)
  renderApp()
  publishSessions({ revision: 1, sessions: [] })
  clickButton('[aria-label="New session"]')
  await waitForDirectoryResults()
  clickButton('[aria-label="Select directory /Users/example/work/service"]')
  const initialMessage = container.querySelector<HTMLTextAreaElement>(
    '.new-session-view textarea',
  )
  if (initialMessage === null) {
    throw new Error('Initial message was not rendered')
  }
  act(() => {
    dispatchKey(initialMessage, 'Enter')
    dispatchKey(initialMessage, 'Enter')
  })

  const snapshot = () => ({
    postCount: fetcher.mock.calls.filter(
      ([input, init]) =>
        requestUrl(input) === '/api/sessions' && init?.method === 'POST',
    ).length,
    formOpen: container.querySelector('.new-session-view') !== null,
    toasts: Array.from(
      container.querySelectorAll(
        '.async-action-toast-stack .async-action-item',
      ),
      (toast) => toast.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    postCount: 1,
    formOpen: true,
    toasts: [],
  })

  await act(async () => {
    resolveLaunchResponse(jsonResponse({ launchId: 'launch-fixture' }))
    await launchResponse
    await flushAsyncState()
  })
  publishSessions({
    revision: 2,
    sessions: [
      {
        ...session('session-launched', 'Created session'),
        launchId: 'launch-fixture',
      },
    ],
  })
  await act(async () => {
    await flushAsyncState()
  })
})

it('opens a launch when its feed entry arrives before the POST response', async () => {
  let resolveLaunchResponse: (response: Response) => void = () => undefined
  const launchResponse = new Promise<Response>((resolve) => {
    resolveLaunchResponse = resolve
  })
  vi.stubGlobal('fetch', createSessionLaunchFetcher(launchResponse))
  renderApp()
  publishSessions({ revision: 1, sessions: [] })
  await startNewSessionFromForm()
  publishSessions({
    revision: 2,
    sessions: [
      {
        ...session('session-launched', 'Created session'),
        launchId: 'launch-fixture',
      },
    ],
  })

  const beforeResponse = () => ({
    formOpen: container.querySelector('.new-session-view') !== null,
    conversationOpen: container.querySelector('.conversation-pane') !== null,
    toasts: Array.from(
      container.querySelectorAll(
        '.async-action-toast-stack .async-action-item',
      ),
      (toast) => toast.textContent,
    ),
  })
  expect(beforeResponse()).toEqual({
    formOpen: true,
    conversationOpen: false,
    toasts: [],
  })

  await act(async () => {
    resolveLaunchResponse(jsonResponse({ launchId: 'launch-fixture' }))
    await launchResponse
    await flushAsyncState()
  })
  const afterResponse = () => ({
    formOpen: container.querySelector('.new-session-view') !== null,
    conversationOpen: container.querySelector('.conversation-pane') !== null,
    selectedTitle: readConversationTitle(),
    toasts: Array.from(
      container.querySelectorAll(
        '.async-action-toast-stack .async-action-item',
      ),
      (toast) => toast.textContent,
    ),
  })
  expect(afterResponse()).toEqual({
    formOpen: false,
    conversationOpen: true,
    selectedTitle: 'Created session',
    toasts: [],
  })
})

it('opens a launched session from a new-session palette', async () => {
  vi.stubGlobal(
    'fetch',
    createSessionLaunchFetcher(jsonResponse({ launchId: 'launch-fixture' })),
  )
  window.history.replaceState(null, '', '/?newSession=palette')
  renderApp()
  publishSessions({ revision: 1, sessions: [] })
  await waitForDirectoryResults()
  await act(async () => userEvent.keyboard('{Enter}'))
  await clickButtonAndFlush('[aria-label="Start session"]')
  publishSessions({
    revision: 2,
    sessions: [
      {
        ...session('session-launched', 'Created session'),
        launchId: 'launch-fixture',
      },
    ],
  })
  await act(async () => {
    await flushAsyncState()
  })

  const snapshot = () => ({
    view: readActiveView(),
    pickerOpen: container.querySelector('.new-session-picker') !== null,
    selectedTitle: readConversationTitle(),
    selectedId: new URLSearchParams(window.location.search).get('session'),
    toasts: Array.from(
      container.querySelectorAll(
        '.async-action-toast-stack .async-action-item',
      ),
      (toast) => toast.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    view: '',
    pickerOpen: false,
    selectedTitle: 'Created session',
    selectedId: 'session-launched',
    toasts: [],
  })
})

it.each([
  ['history back', 'back'],
  ['another session', 'session'],
] as const)(
  'keeps the launch in Activity after leaving by %s',
  async (_method, leaveBy) => {
    vi.stubGlobal(
      'fetch',
      createSessionLaunchFetcher(jsonResponse({ launchId: 'launch-fixture' })),
    )
    window.history.replaceState(null, '', '/?session=session-before')
    renderApp()
    publishSessions({
      revision: 1,
      sessions: [session('session-before', 'Previous session')],
    })
    clickButton('[aria-label="New session"]')
    await waitForDirectoryResults()
    clickButton('[aria-label="Select directory /Users/example/work/service"]')
    const initialMessage = container.querySelector<HTMLTextAreaElement>(
      '.new-session-view textarea',
    )
    if (initialMessage === null) {
      throw new Error('Initial message was not rendered')
    }
    await act(async () => {
      await userEvent.type(initialMessage, 'Hi from the launch fixture')
    })
    await clickButtonAndFlush('[aria-label="Start session"]')
    if (leaveBy === 'back') {
      await act(async () => {
        await changeHistory('back')
      })
    } else {
      clickButton(
        '.repository-nav .nav-row-button:has([title="Previous session"])',
      )
      await waitForComposerActions()
    }
    publishSessions({
      revision: 2,
      sessions: [
        session('session-before', 'Previous session'),
        {
          ...session('session-launched', 'Created session'),
          launchId: 'launch-fixture',
        },
      ],
    })
    await act(async () => {
      await flushAsyncState()
    })
    const selectionSnapshot = () => ({
      selectedTitle: readConversationTitle() ?? readItemTitle(),
      selectedId: new URLSearchParams(window.location.search).get('session'),
    })
    expect(selectionSnapshot()).toEqual({
      selectedTitle: 'Previous session',
      selectedId: 'session-before',
    })
    clickButton('.async-action-activity-button')

    const row = container.querySelector<HTMLElement>(
      '.async-action-activity-list .async-action-item',
    )
    const timeText = row?.querySelector('time')?.textContent ?? ''
    const rowSnapshot = () => ({
      text: (row?.textContent ?? '').replace(timeText, ''),
      launchMessage: row?.querySelector('.async-action-launch-message')
        ?.textContent,
      repo: row?.querySelector('.async-action-launch-repo')?.textContent,
      buttons: Array.from(
        row?.querySelectorAll('button') ?? [],
        (button) => button.textContent,
      ),
    })
    expect(rowSnapshot()).toEqual({
      text: 'Session startedHi from the launch fixture/Users/example/work/serviceOpen',
      launchMessage: 'Hi from the launch fixture',
      repo: '/Users/example/work/service',
      buttons: ['Open'],
    })

    await act(async () => {
      row?.querySelector<HTMLButtonElement>('button')?.click()
      await flushAsyncState()
    })
    const snapshot = () => ({
      newSessionFormOpen: container.querySelector('.new-session-view') !== null,
      selectedTitle: readConversationTitle(),
      selectedId: new URLSearchParams(window.location.search).get('session'),
      activityOpen: container.querySelector('[aria-label="Activity"]') !== null,
    })
    expect(snapshot()).toEqual({
      newSessionFormOpen: false,
      selectedTitle: 'Created session',
      selectedId: 'session-launched',
      activityOpen: false,
    })
  },
)

it('shows a launch failure and allows another attempt', async () => {
  const fetcher = createSessionLaunchFetcher(
    jsonResponse({ error: 'The session could not be started.' }, 400),
  )
  vi.stubGlobal('fetch', fetcher)
  renderApp()
  publishSessions({ revision: 1, sessions: [] })
  await startNewSessionFromForm()

  const snapshot = () => ({
    error: container.querySelector('.composer-status')?.textContent,
    startDisabled: container.querySelector<HTMLButtonElement>(
      '[aria-label="Start session"]',
    )?.disabled,
    storedDraft: readStoredNewSessionDraft(),
    toasts: Array.from(
      container.querySelectorAll(
        '.async-action-toast-stack .async-action-item',
      ),
      (toast) => toast.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    error: 'The session could not be started.',
    startDisabled: false,
    storedDraft: {
      version: 2,
      savedAt: '<saved-at>',
      directory: { path: '/Users/example/work/service', source: 'recent' },
      directoryQuery: '',
      engine: 'claude',
      selections: {
        claude: { model: null, effort: null },
        codex: { model: null, effort: null },
      },
      startFrom: { kind: 'no-worktree' },
      vibe: false,
      initialMessage: '',
    },
    toasts: [],
  })
})

it('keeps a launch in Activity when the form closes during the POST', async () => {
  let resolveLaunchResponse: (response: Response) => void = () => undefined
  const launchResponse = new Promise<Response>((resolve) => {
    resolveLaunchResponse = resolve
  })
  const fetcher = createSessionLaunchFetcher(launchResponse)
  vi.stubGlobal('fetch', fetcher)
  renderApp()
  publishSessions({ revision: 1, sessions: [] })
  clickButton('[aria-label="New session"]')
  await waitForDirectoryResults()
  clickButton('[aria-label="Select directory /Users/example/work/service"]')
  clickButton('[aria-label="Start session"]')
  const closedForm = waitForPopState()
  pressEscapeInNewSessionInput()
  await act(async () => {
    await closedForm
  })
  clickButton('.async-action-activity-button')
  const runningRow = container.querySelector<HTMLElement>(
    '.async-action-activity-list .async-action-item',
  )
  const runningTimeText = runningRow?.querySelector('time')?.textContent ?? ''
  const beforeResponse = () => ({
    formOpen: container.querySelector('.new-session-view') !== null,
    toast: Array.from(
      container.querySelectorAll(
        '.async-action-toast-stack .async-action-item',
      ),
      (toast) => toast.textContent,
    ),
    activityText: (runningRow?.textContent ?? '').replace(runningTimeText, ''),
    postCount: fetcher.mock.calls.filter(
      ([input, init]) =>
        requestUrl(input) === '/api/sessions' && init?.method === 'POST',
    ).length,
  })
  expect(beforeResponse()).toEqual({
    formOpen: false,
    toast: ['Starting session/Users/example/work/service'],
    activityText: 'Starting session/Users/example/work/service',
    postCount: 1,
  })
  await act(async () => {
    resolveLaunchResponse(jsonResponse({ launchId: 'launch-fixture' }))
    await launchResponse
    await flushAsyncState()
  })
  publishSessions({
    revision: 2,
    sessions: [
      {
        ...session('session-launched', 'Created session'),
        launchId: 'launch-fixture',
      },
    ],
  })
  await act(async () => {
    await flushAsyncState()
  })

  const snapshot = () => ({
    newSessionFormOpen: container.querySelector('.new-session-view') !== null,
    conversationScreen: new URLSearchParams(window.location.search).get(
      'screen',
    ),
    toast: Array.from(
      container.querySelectorAll(
        '.async-action-toast-stack .async-action-item',
      ),
      (toast) => toast.textContent,
    ),
    activityRow: (() => {
      const row = container.querySelector<HTMLElement>(
        '.async-action-activity-list .async-action-item',
      )
      const timeText = row?.querySelector('time')?.textContent ?? ''
      return (row?.textContent ?? '').replace(timeText, '')
    })(),
  })
  expect(snapshot()).toEqual({
    newSessionFormOpen: false,
    conversationScreen: null,
    toast: ['Session started/Users/example/work/serviceOpen'],
    activityRow: 'Session started/Users/example/work/serviceOpen',
  })
})

it('resets the form when history back hands a launch to Activity', async () => {
  let resolveLaunchResponse: (response: Response) => void = () => undefined
  const launchResponse = new Promise<Response>((resolve) => {
    resolveLaunchResponse = resolve
  })
  const fetcher = createSessionLaunchFetcher(launchResponse)
  vi.stubGlobal('fetch', fetcher)
  window.history.replaceState(null, '', '/?session=session-before')
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-before', 'Previous session')],
  })
  clickButton('[aria-label="New session"]')
  await waitForDirectoryResults()
  clickButton('[aria-label="Select directory /Users/example/work/service"]')
  const initialMessage = container.querySelector<HTMLTextAreaElement>(
    '.new-session-view textarea',
  )
  if (initialMessage === null) {
    throw new Error('Initial message was not rendered')
  }
  await act(async () => {
    await userEvent.type(initialMessage, 'Keep this message out of history')
  })
  clickButton('[aria-label="Start session"]')

  await act(async () => {
    await changeHistory('back')
  })
  await act(async () => {
    await changeHistory('forward')
  })

  const restoredMessage = container.querySelector<HTMLTextAreaElement>(
    '.new-session-view textarea',
  )
  const restoredDirectory = container.querySelector<HTMLElement>(
    '.directory-field-path',
  )
  const snapshot = () => ({
    formOpen: container.querySelector('.new-session-view') !== null,
    directory: restoredDirectory?.textContent,
    initialMessage: restoredMessage?.value,
    postCount: fetcher.mock.calls.filter(
      ([input, init]) =>
        requestUrl(input) === '/api/sessions' && init?.method === 'POST',
    ).length,
    toasts: Array.from(
      container.querySelectorAll(
        '.async-action-toast-stack .async-action-item',
      ),
      (toast) => toast.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    formOpen: true,
    directory: undefined,
    initialMessage: undefined,
    postCount: 1,
    toasts: [
      'Starting sessionKeep this message out of history/Users/example/work/service',
    ],
  })

  await act(async () => {
    resolveLaunchResponse(jsonResponse({ launchId: 'launch-fixture' }))
    await launchResponse
    await flushAsyncState()
  })
  publishSessions({
    revision: 2,
    sessions: [
      session('session-before', 'Previous session'),
      {
        ...session('session-launched', 'Created session'),
        launchId: 'launch-fixture',
      },
    ],
  })
  await act(async () => {
    await flushAsyncState()
  })
})

it('shows a background launch failure and retries the POST', async () => {
  let resolveLaunchResponse: (response: Response) => void = () => undefined
  const launchResponse = new Promise<Response>((resolve) => {
    resolveLaunchResponse = resolve
  })
  let postCount = 0
  const fetcher = vi.fn<typeof fetch>((input, init) => {
    const url = requestUrl(input)
    if (url === '/api/directories') {
      return Promise.resolve(
        jsonResponse({ directories: [exampleLaunchDirectory] }),
      )
    }
    if (url === '/api/sessions' && init?.method === 'POST') {
      postCount += 1
      return postCount === 1
        ? launchResponse
        : Promise.resolve(jsonResponse({ launchId: 'launch-retry' }))
    }
    return mockPendingResponse()
  })
  vi.stubGlobal('fetch', fetcher)
  renderApp()
  publishSessions({ revision: 1, sessions: [] })
  clickButton('[aria-label="New session"]')
  await waitForDirectoryResults()
  clickButton('[aria-label="Select directory /Users/example/work/service"]')
  clickButton('[aria-label="Start session"]')
  const closedForm = waitForPopState()
  pressEscapeInNewSessionInput()
  await act(async () => {
    await closedForm
  })
  await act(async () => {
    resolveLaunchResponse(
      jsonResponse({ error: 'The session could not be started.' }, 400),
    )
    await launchResponse
    await flushAsyncState()
  })

  const failureSnapshot = () => ({
    formOpen: container.querySelector('.new-session-view') !== null,
    postCount,
    toast: Array.from(
      container.querySelectorAll(
        '.async-action-toast-stack .async-action-item',
      ),
      (item) => item.textContent,
    ),
  })
  expect(failureSnapshot()).toEqual({
    formOpen: false,
    postCount: 1,
    toast: [
      'Could not start session/Users/example/work/serviceThe session could not be started.RetryDetails',
    ],
  })

  await act(async () => {
    container
      .querySelector<HTMLButtonElement>(
        '.async-action-toast-stack .async-action-controls button',
      )
      ?.click()
    await flushAsyncState()
  })
  publishSessions({
    revision: 2,
    sessions: [
      {
        ...session('session-retried', 'Retried session'),
        launchId: 'launch-retry',
      },
    ],
  })
  await act(async () => {
    await flushAsyncState()
  })

  clickButton('.async-action-activity-button')
  const retrySnapshot = () => ({
    postCount,
    toast: Array.from(
      container.querySelectorAll(
        '.async-action-toast-stack .async-action-item',
      ),
      (item) => item.textContent,
    ),
    activityRow: (() => {
      const row = container.querySelector<HTMLElement>(
        '.async-action-activity-list .async-action-item',
      )
      const timeText = row?.querySelector('time')?.textContent ?? ''
      return (row?.textContent ?? '').replace(timeText, '')
    })(),
  })
  expect(retrySnapshot()).toEqual({
    postCount: 2,
    toast: ['Session started/Users/example/work/serviceOpen'],
    activityRow: 'Session started/Users/example/work/serviceOpen',
  })
})

it.each([
  ['desktop', false, '?session=session%2Fpalette&screen=conversation'],
  ['mobile', true, '?session=session%2Fpalette&screen=conversation'],
] as const)(
  'opens a session beside on %s without navigating the current tab',
  async (_name, isMobile, expectedUrl) => {
    const open = vi.spyOn(window, 'open').mockImplementation(() => null)
    if (isMobile) setMobileViewport(true)
    renderApp()
    publishSessions({
      revision: 1,
      sessions: [session('session/palette', 'Distinctive review session')],
    })
    act(() => {
      dispatchKey(window, 'k', { ctrlKey: true })
    })
    const input = container.querySelector<HTMLInputElement>(
      '[aria-label="Jump to a session, tq task or project, or type > for commands"]',
    )
    if (input === null) throw new Error('Palette input was not rendered')
    await act(async () => {
      await userEvent.type(input, 'Distinctive review session')
    })
    act(() => {
      dispatchKey(input, 'Enter', { ctrlKey: true })
    })

    const getActual = () => ({
      openCalls: open.mock.calls,
      paletteOpen: container.querySelector('[aria-label="Jump to"]') !== null,
    })
    expect(getActual()).toEqual({
      openCalls: [[expectedUrl, '_blank', 'noopener,noreferrer']],
      paletteOpen: false,
    })
  },
)

it('lists the sessions of a selected project in the palette on a phone', async () => {
  setPlatform('MacIntel')
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session(
        'session-mobile-project',
        'Review mobile project',
        'needs_action',
      ),
    ],
  })
  act(() => {
    setMobileViewport(true)
    dispatchKey(window, 'k', { metaKey: true })
  })
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Jump to a session, tq task or project, or type > for commands"]',
  )
  if (input === null) throw new Error('Palette input was not rendered')

  await act(async () => {
    await userEvent.type(input, '@sample project')
    await userEvent.keyboard('{Enter}')
  })

  const snapshot = () => ({
    chip: container.querySelector('.command-palette-chip-label')?.textContent,
    sessions: Array.from(
      container.querySelectorAll('.command-palette-item .session-title'),
      (title) => title.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    chip: 'sample project',
    sessions: ['Review mobile project'],
  })
})

it('closes done sessions without later to-dos from the palette command', async () => {
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockImplementation(mockSessionActionFetch)
  vi.stubGlobal('fetch', fetchMock)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-active', 'Active session', 'needs_action'),
      session('session-done-a', 'First finished session', 'done'),
      session('session-done-b', 'Second finished session', 'done'),
      {
        ...session(
          'session-done-with-todos',
          'Finished session with later work',
          'done',
        ),
        todoLaterCount: 1,
      },
    ],
  })
  act(() => {
    dispatchKey(window, 'k', { ctrlKey: true })
  })
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Jump to a session, tq task or project, or type > for commands"]',
  )
  if (input === null) throw new Error('Palette input was not rendered')

  await act(async () => {
    await userEvent.type(input, '>Close all done')
    await userEvent.keyboard('{Enter}')
    await flushAsyncState()
  })

  const closeUrls = fetchMock.mock.calls
    .map(([request]) => requestUrl(request))
    .filter((url) => url.endsWith('/close'))
  const closeActionToasts = Array.from(
    document.querySelectorAll(
      '.async-action-toast-stack .async-action-item--success',
    ),
    (item) => item.textContent,
  )
  const closeSnapshot = () => ({ closeUrls, closeActionToasts })
  expect(closeSnapshot()).toEqual({
    closeUrls: [
      '/api/sessions/session-done-a/close',
      '/api/sessions/session-done-b/close',
    ],
    closeActionToasts: [
      'Closed sessionSecond finished session',
      'Closed sessionFirst finished session',
    ],
  })
})

it('stops the close batch and reports the failed session', async () => {
  const fetchMock = vi.fn<typeof fetch>().mockImplementation((input) =>
    requestUrl(input).endsWith('/close')
      ? Promise.resolve(
          new Response(
            JSON.stringify({
              error: 'Could not close Unarchivable session.',
            }),
            { status: 500 },
          ),
        )
      : mockSessionActionFetch(input),
  )
  vi.stubGlobal('fetch', fetchMock)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-failed-close', 'Unarchivable session', 'done'),
      session('session-not-attempted', 'Later done session', 'done'),
    ],
  })
  act(() => {
    dispatchKey(window, 'k', { ctrlKey: true })
  })
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Jump to a session, tq task or project, or type > for commands"]',
  )
  if (input === null) throw new Error('Palette input was not rendered')

  await act(async () => {
    await userEvent.type(input, '>Close all done')
    await userEvent.keyboard('{Enter}')
    await flushAsyncState()
  })

  const snapshot = () => ({
    error:
      container.querySelector('.load-message.is-error')?.textContent ?? null,
    toast: container.querySelector('.async-action-toast-stack')?.textContent,
    closeUrls: fetchMock.mock.calls
      .map(([request]) => requestUrl(request))
      .filter((url) => url.endsWith('/close')),
  })
  expect(snapshot()).toEqual({
    error: null,
    toast:
      'Close failedUnarchivable sessionCould not close Unarchivable session.Retry',
    closeUrls: ['/api/sessions/session-failed-close/close'],
  })
})

it('retries a failed Done close from the action toast', async () => {
  let closeAttempts = 0
  const fetchMock = vi.fn<typeof fetch>().mockImplementation((input) => {
    if (!requestUrl(input).endsWith('/close')) {
      return mockSessionActionFetch(input)
    }
    closeAttempts += 1
    return Promise.resolve(
      closeAttempts === 1
        ? new Response(
            JSON.stringify({ error: 'Could not close Unarchivable session.' }),
            { status: 500 },
          )
        : new Response(null, { status: 204 }),
    )
  })
  vi.stubGlobal('fetch', fetchMock)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-failed-close', 'Unarchivable session', 'done')],
  })
  act(() => {
    dispatchKey(window, 'k', { ctrlKey: true })
  })
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Jump to a session, tq task or project, or type > for commands"]',
  )
  if (input === null) throw new Error('Palette input was not rendered')

  await act(async () => {
    await userEvent.type(input, '>Close all done')
    await userEvent.keyboard('{Enter}')
    await flushAsyncState()
  })
  const closeUrls = () =>
    fetchMock.mock.calls
      .map(([request]) => requestUrl(request))
      .filter((url) => url.endsWith('/close'))
  const initialSnapshot = () => ({
    error:
      container.querySelector('.load-message.is-error')?.textContent ?? null,
    toast: container.querySelector('.async-action-toast-stack')?.textContent,
    closeUrls: closeUrls(),
  })
  expect(initialSnapshot()).toEqual({
    error: null,
    toast:
      'Close failedUnarchivable sessionCould not close Unarchivable session.Retry',
    closeUrls: ['/api/sessions/session-failed-close/close'],
  })

  await act(async () => {
    container
      .querySelector<HTMLButtonElement>(
        '.async-action-toast-stack .async-action-controls button',
      )
      ?.click()
    await flushAsyncState()
  })
  const retrySnapshot = () => ({
    error:
      container.querySelector('.load-message.is-error')?.textContent ?? null,
    toast: container.querySelector('.async-action-toast-stack')?.textContent,
    closeUrls: closeUrls(),
  })
  expect(retrySnapshot()).toEqual({
    error: null,
    toast: 'Closed sessionUnarchivable session',
    closeUrls: [
      '/api/sessions/session-failed-close/close',
      '/api/sessions/session-failed-close/close',
    ],
  })
})

it('closes all Done sessions from the Inbox heading and reports failures', async () => {
  const fetchMock = vi.fn<typeof fetch>().mockImplementation((input) =>
    requestUrl(input).endsWith('/close')
      ? Promise.resolve(
          new Response(
            JSON.stringify({
              error: 'Could not close Unarchivable session.',
            }),
            { status: 500 },
          ),
        )
      : mockSessionActionFetch(input),
  )
  vi.stubGlobal('fetch', fetchMock)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-failed-close', 'Unarchivable session', 'done'),
      session('session-not-attempted', 'Later done session', 'done'),
    ],
  })

  await act(async () => {
    container
      .querySelector<HTMLButtonElement>('.done-collapsed-row .inbox-close-all')
      ?.click()
    await flushAsyncState()
  })

  const snapshot = () => ({
    error:
      container.querySelector('.load-message.is-error')?.textContent ?? null,
    toast: container.querySelector('.async-action-toast-stack')?.textContent,
    closeUrls: fetchMock.mock.calls
      .map(([request]) => requestUrl(request))
      .filter((url) => url.endsWith('/close')),
  })
  expect(snapshot()).toEqual({
    error: null,
    toast:
      'Close failedUnarchivable sessionCould not close Unarchivable session.Retry',
    closeUrls: ['/api/sessions/session-failed-close/close'],
  })
})

it.each([
  {
    caseName: 'unmerged worktree',
    code: 'unmerged_worktree',
    message:
      'Branch `sample-branch` is not merged (pull request is open); close the session while keeping its worktree to continue',
    sessionId: 'session-unmerged',
    checks: {
      path: '/worktrees/example-unmerged',
      files: [],
      changes: [],
      commits: [
        {
          sha: '1111111111111111111111111111111111111111',
          subject: 'add example implementation',
        },
      ],
      branch: 'feature/example-unmerged',
      merged: false,
      reason: 'The example pull request is still open.',
      processes: [],
      commitInspectionUnavailable: false,
      processInspectionUnavailable: false,
      worktrees: [],
    },
    summary: 'Left in the worktree: branch not merged',
  },
  {
    caseName: 'dirty worktree',
    code: 'dirty_worktree',
    message:
      'Worktree contains uncommitted changes or untracked files: /worktrees/sample; commit or move them before closing',
    sessionId: 'session-dirty',
    checks: {
      path: '/worktrees/example-dirty',
      files: ['src/example.ts'],
      changes: [{ status: 'M', path: 'src/example.ts' }],
      commits: [],
      branch: 'feature/example-dirty',
      merged: true,
      reason: null,
      processes: [],
      commitInspectionUnavailable: false,
      processInspectionUnavailable: false,
      worktrees: [],
    },
    summary: 'Left in the worktree: 1 uncommitted file',
  },
  {
    caseName: 'worktree with running processes',
    code: 'worktree_process_guard',
    message:
      "Worktree '/worktrees/sample' contains running processes: 42 (editor). Stop them and retry, or close the session while keeping the worktree.",
    sessionId: 'session-busy-processes',
    checks: {
      path: '/worktrees/example-busy',
      files: [],
      changes: [],
      commits: [],
      branch: 'feature/example-busy',
      merged: true,
      reason: null,
      processes: [{ pid: 12345, name: 'example-server' }],
      commitInspectionUnavailable: false,
      processInspectionUnavailable: false,
      worktrees: [],
    },
    summary: 'Left in the worktree: 1 running process',
  },
  {
    caseName: 'worktree whose processes cannot be checked',
    code: 'worktree_process_guard',
    message:
      "Could not inspect processes in worktree '/worktrees/sample'. Ensure lsof and ps are available and working, or close the session while keeping the worktree.",
    sessionId: 'session-uncheckable-processes',
    checks: {
      path: '/worktrees/example-unknown',
      files: [],
      changes: [],
      commits: [],
      branch: null,
      merged: null,
      reason: null,
      processes: [],
      commitInspectionUnavailable: false,
      processInspectionUnavailable: true,
      worktrees: [],
    },
    summary: 'Left in the worktree: process inspection unavailable',
  },
])(
  'offers to keep a $caseName and retries Close with that choice',
  async ({ code, message, sessionId, checks, summary }) => {
    const failureChecks = {
      ...checks,
      worktrees: [
        {
          sessionId,
          path: checks.path,
          changes: checks.changes,
          commits: checks.commits,
          commitInspectionUnavailable: checks.commitInspectionUnavailable,
          branch: checks.branch,
        },
      ],
    }
    const closeBodies: string[] = []
    const fetchMock = vi
      .fn<typeof fetch>()
      .mockImplementation((input, init) => {
        if (!requestUrl(input).endsWith('/close')) {
          return mockSessionActionFetch(input)
        }
        closeBodies.push(typeof init?.body === 'string' ? init.body : '')
        return Promise.resolve(
          closeBodies.length === 1
            ? new Response(
                JSON.stringify({
                  error: message,
                  code,
                  checks: failureChecks,
                }),
                { status: 409 },
              )
            : new Response(null, { status: 204 }),
        )
      })
    vi.stubGlobal('fetch', fetchMock)
    renderApp()
    publishSessions({
      revision: 1,
      sessions: [
        session(sessionId, 'Session with retained worktree', 'done'),
        session(
          'child-session',
          'Living child session',
          'in_progress',
          8,
          'sample project',
          null,
          [sessionId],
        ),
      ],
    })
    clickButton('.done-toggle')
    act(() => {
      container
        .querySelector<HTMLButtonElement>('.done-section [data-session-row]')
        ?.click()
    })
    await act(async () => {
      await flushAsyncState()
    })
    await act(async () => {
      container.querySelector<HTMLButtonElement>('.conversation-close')?.click()
      await flushAsyncState()
    })
    await act(async () => {
      document
        .querySelector<HTMLButtonElement>('.confirm-dialog-secondary-action')
        ?.click()
      await flushAsyncState()
    })
    const initialFailure = {
      error:
        container.querySelector('.load-message.is-error')?.textContent ?? null,
      toast: container.querySelector('.async-action-toast-stack')?.textContent,
    }
    expect(initialFailure).toEqual({
      error: null,
      toast: `Close failedSession with retained worktree${summary}Close anywayKeep worktreeDiscard changes…RetryDetails`,
    })
    await act(async () => {
      container
        .querySelector<HTMLButtonElement>(
          '.async-action-toast-stack button:not(.async-action-dismiss)',
        )
        ?.click()
      await flushAsyncState()
    })

    function closeRetrySnapshot() {
      return {
        initialFailure,
        closeBodies: closeBodies.map((body) => JSON.parse(body) as unknown),
      }
    }
    expect(closeRetrySnapshot()).toEqual({
      initialFailure: {
        error: null,
        toast: `Close failedSession with retained worktree${summary}Close anywayKeep worktreeDiscard changes…RetryDetails`,
      },
      closeBodies: [
        {
          keepWorktree: false,
          stopAndClose: true,
          closeChildren: true,
        },
        { keepWorktree: true, stopAndClose: true, closeChildren: true },
      ],
    })
  },
)

it('shows every close check in Activity and opens the failed worktree in a terminal', async () => {
  const checks = {
    path: '/worktrees/example-project',
    files: ['src/example.ts', 'src/example.test.ts'],
    changes: [
      { status: 'M', path: 'src/example.ts' },
      { status: 'A', path: 'src/example.test.ts' },
    ],
    commits: [
      {
        sha: '1111111111111111111111111111111111111111',
        subject: 'add fictional example coverage',
      },
    ],
    branch: 'feature/example-work',
    merged: false,
    reason: 'The example pull request is still open.',
    processes: [
      { pid: 12345, name: 'example-server' },
      { pid: 23456, name: 'example-watcher' },
    ],
    commitInspectionUnavailable: false,
    processInspectionUnavailable: false,
    worktrees: [],
  }
  const closeBodies: unknown[] = []
  const requestUrls: string[] = []
  const fetchMock = vi.fn<typeof fetch>().mockImplementation((input, init) => {
    const url = requestUrl(input)
    requestUrls.push(url)
    if (url.endsWith('/close')) {
      closeBodies.push(
        typeof init?.body === 'string' ? JSON.parse(init.body) : null,
      )
      return Promise.resolve(
        closeBodies.length === 1
          ? new Response(
              JSON.stringify({
                error: 'The session could not be closed.',
                code: 'unmerged_worktree',
                checks,
              }),
              { status: 409 },
            )
          : new Response(null, { status: 204 }),
      )
    }
    return mockSessionActionFetch(input)
  })
  vi.stubGlobal('fetch', fetchMock)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-example-close', 'Example session', 'done')],
  })
  clickButton('.done-toggle')
  act(() => {
    container.querySelector<HTMLButtonElement>('[data-session-row]')?.click()
  })
  await act(async () => {
    await flushAsyncState()
  })
  await act(async () => {
    container.querySelector<HTMLButtonElement>('.conversation-close')?.click()
    await flushAsyncState()
  })
  await act(async () => {
    container
      .querySelector<HTMLButtonElement>(
        '.async-action-toast-stack .async-action-controls button:nth-child(3)',
      )
      ?.click()
    await flushAsyncState()
  })

  const activity = container.querySelector<HTMLElement>(
    '.async-action-activity-list .async-action-item',
  )
  const conversationLine = container.querySelector(
    '.conversation-pane .async-action-item--line',
  )
  const activitySnapshot = () => {
    const normalizedActivity = activity?.cloneNode(true)
    let normalizedTime: string | null = null
    let buttons: (string | null)[] = []
    if (normalizedActivity instanceof HTMLElement) {
      const time = normalizedActivity.querySelector('time')
      time?.replaceChildren('<time>')
      normalizedTime = time?.textContent ?? null
      buttons = Array.from(
        normalizedActivity.querySelectorAll<HTMLButtonElement>('button'),
        (button) => button.textContent,
      )
    }
    return {
      text: normalizedActivity?.textContent,
      time: normalizedTime,
      buttons,
      conversationLine: conversationLine?.textContent.replace(
        / · \d{2}:\d{2}$/,
        ' · <time>',
      ),
    }
  }
  expect(activitySnapshot()).toEqual({
    text: 'Close failedExample sessionUncommitted changessrc/example.ts · src/example.test.ts2 filesBranch feature/example-workThe example pull request is still open.Not mergedRunning processes12345 example-server · 23456 example-watcher2 running/worktrees/example-projectClose and keep worktreeRetryOpen in terminal<time>',
    time: '<time>',
    buttons: ['Close and keep worktree', 'Retry', 'Open in terminal'],
    conversationLine:
      'Close failedLeft in the worktree: 2 uncommitted files, branch not merged, 2 running processesClose and keep worktreeRetry · <time>',
  })

  await act(async () => {
    Array.from(
      container.querySelectorAll<HTMLButtonElement>(
        '.async-action-activity-list button',
      ),
    )
      .find((button) => button.textContent === 'Open in terminal')
      ?.click()
    await flushAsyncState()
  })
  await act(async () => {
    Array.from(
      container.querySelectorAll<HTMLButtonElement>(
        '.async-action-toast-stack .async-action-controls button',
      ),
    )
      .find((button) => button.textContent === 'Close and keep worktree')
      ?.click()
    await flushAsyncState()
  })

  const snapshot = () => ({
    closeBodies,
    focusUrls: requestUrls.filter((url) => url.endsWith('/focus')),
    activityOpen: container.querySelector('[aria-label="Activity"]') !== null,
  })
  expect(snapshot()).toEqual({
    closeBodies: [{ keepWorktree: false }, { keepWorktree: true }],
    focusUrls: ['/api/sessions/session-example-close/focus'],
    activityOpen: false,
  })
})

it('requires a new review when the worktree changes during discard confirmation', async () => {
  const confirmedWorktree = {
    sessionId: 'session-sample-discard',
    path: '/worktrees/sample-discard',
    changes: [{ status: 'M', path: 'src/sample.ts' }],
    commits: [
      {
        sha: '1111111111111111111111111111111111111111',
        subject: 'add sample behavior',
      },
    ],
    branch: 'feature/sample-discard',
    commitInspectionUnavailable: false,
  }
  const confirmedChecks = {
    path: '/worktrees/sample-discard',
    files: ['src/sample.ts'],
    changes: [{ status: 'M', path: 'src/sample.ts' }],
    commits: [
      {
        sha: '1111111111111111111111111111111111111111',
        subject: 'add sample behavior',
      },
    ],
    branch: 'feature/sample-discard',
    merged: false,
    reason: 'The sample branch has not merged yet.',
    processes: [],
    commitInspectionUnavailable: false,
    processInspectionUnavailable: false,
    worktrees: [confirmedWorktree],
  }
  const changedChecks = {
    ...confirmedChecks,
    files: ['src/sample.ts', 'tmp/new-output.log'],
    changes: [
      { status: 'M', path: 'src/sample.ts' },
      { status: '??', path: 'tmp/new-output.log' },
    ],
    commits: [
      ...confirmedChecks.commits,
      {
        sha: '2222222222222222222222222222222222222222',
        subject: 'add another sample behavior',
      },
    ],
    worktrees: [
      {
        ...confirmedWorktree,
        changes: [
          { status: 'M', path: 'src/sample.ts' },
          { status: '??', path: 'tmp/new-output.log' },
        ],
        commits: [
          ...confirmedWorktree.commits,
          {
            sha: '2222222222222222222222222222222222222222',
            subject: 'add another sample behavior',
          },
        ],
      },
    ],
  }
  const closeBodies: unknown[] = []
  const actionLabels = () => ({
    toast: Array.from(
      container.querySelectorAll(
        '.async-action-toast-stack .async-action-item-content strong',
      ),
      (element) => element.textContent,
    ),
    conversation: Array.from(
      container.querySelectorAll(
        '.conversation-pane .async-action-item--line .async-action-item-content strong',
      ),
      (element) => element.textContent,
    ),
  })
  const fetchMock = vi.fn<typeof fetch>().mockImplementation((input, init) => {
    if (!requestUrl(input).endsWith('/close')) {
      return mockSessionActionFetch(input)
    }
    const body =
      typeof init?.body === 'string' ? (JSON.parse(init.body) as unknown) : null
    closeBodies.push(body)
    if (closeBodies.length === 1) {
      return Promise.resolve(
        Response.json(
          {
            error: 'The worktree still contains local changes.',
            code: 'dirty_worktree',
            checks: confirmedChecks,
          },
          { status: 409 },
        ),
      )
    }
    if (closeBodies.length === 2) {
      return Promise.resolve(
        Response.json(
          {
            error: 'The worktree changed after confirmation.',
            code: 'close_checks_changed',
            checks: changedChecks,
          },
          { status: 409 },
        ),
      )
    }
    return Promise.resolve(new Response(null, { status: 204 }))
  })
  vi.stubGlobal('fetch', fetchMock)
  selectFromUrl('session-sample-discard')
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-sample-discard', 'Review sample changes', 'later'),
      session(
        'child-session',
        'Living child session',
        'in_progress',
        8,
        'sample project',
        null,
        ['session-sample-discard'],
      ),
    ],
  })
  act(() => {
    dispatchKey(window, 'e')
  })
  await act(async () => {
    document
      .querySelector<HTMLButtonElement>('.confirm-dialog-secondary-action')
      ?.click()
    await flushAsyncState()
  })

  const discardButton = Array.from(
    container.querySelectorAll<HTMLButtonElement>(
      '.async-action-toast-stack button',
    ),
  ).find((button) => button.textContent === 'Discard changes…')
  if (discardButton === undefined) {
    throw new Error('The close failure did not offer discard')
  }
  await act(async () => {
    discardButton.click()
    await flushAsyncState()
  })
  await act(async () => {
    document
      .querySelector<HTMLButtonElement>('.confirm-dialog-confirm')
      ?.click()
    await flushAsyncState()
  })
  expect(actionLabels()).toEqual({
    toast: ['Did not delete worktree'],
    conversation: ['Did not delete worktree'],
  })

  const reviewAgainButton = Array.from(
    container.querySelectorAll<HTMLButtonElement>(
      '.async-action-toast-stack button',
    ),
  ).find((button) => button.textContent === 'Review again')
  if (reviewAgainButton === undefined) {
    throw new Error('The changed discard did not offer another review')
  }
  await act(async () => {
    reviewAgainButton.click()
    await flushAsyncState()
  })

  const reviewDialog = document.querySelector<HTMLElement>(
    '.session-discard-confirmation',
  )
  const reviewSnapshot = () => ({
    title: reviewDialog?.querySelector('h2')?.textContent,
    description: reviewDialog?.querySelector(
      '.session-discard-confirmation__description',
    )?.textContent,
    newItems: Array.from(
      reviewDialog?.querySelectorAll(
        '.session-discard-confirmation__new-badge',
      ) ?? [],
      (badge) => badge.textContent,
    ),
  })
  expect(reviewSnapshot()).toEqual({
    title: 'Review the changes again',
    description:
      'Nothing was deleted: 1 new file and 1 new commit appeared after you confirmed. Discarding deletes these too.',
    newItems: ['New', 'New'],
  })

  await act(async () => {
    reviewDialog
      ?.querySelector<HTMLButtonElement>('.confirm-dialog-confirm')
      ?.click()
    await flushAsyncState()
  })
  expect(actionLabels()).toEqual({
    toast: ['Closed session and deleted worktree'],
    conversation: ['Closed session and deleted worktree'],
  })
  expect(closeBodies).toEqual([
    { keepWorktree: false, stopAndClose: true, closeChildren: true },
    {
      keepWorktree: false,
      stopAndClose: true,
      closeChildren: true,
      discard: {
        'session-sample-discard': {
          path: '/worktrees/sample-discard',
          branch: 'feature/sample-discard',
          changes: [{ status: 'M', path: 'src/sample.ts' }],
          commits: ['1111111111111111111111111111111111111111'],
        },
      },
    },
    {
      keepWorktree: false,
      stopAndClose: true,
      closeChildren: true,
      discard: {
        'session-sample-discard': {
          path: '/worktrees/sample-discard',
          branch: 'feature/sample-discard',
          changes: [
            { status: 'M', path: 'src/sample.ts' },
            { status: '??', path: 'tmp/new-output.log' },
          ],
          commits: [
            '1111111111111111111111111111111111111111',
            '2222222222222222222222222222222222222222',
          ],
        },
      },
    },
  ])
})

it('discards a descendant worktree when the parent uses the main checkout', async () => {
  const childSessionId = 'child-with-worktree'
  const checks = {
    path: '/checkout/main',
    files: [],
    changes: [],
    commits: [],
    branch: 'main',
    merged: true,
    reason: null,
    processes: [],
    commitInspectionUnavailable: false,
    processInspectionUnavailable: false,
    worktrees: [
      {
        sessionId: childSessionId,
        path: '/worktrees/child-feature',
        changes: [],
        commits: [
          {
            sha: '3333333333333333333333333333333333333333',
            subject: 'Add the sample export format',
          },
        ],
        commitInspectionUnavailable: false,
        branch: 'feature/sample-export',
      },
    ],
  }
  const closeBodies: unknown[] = []
  const fetchMock = vi.fn<typeof fetch>().mockImplementation((input, init) => {
    if (!requestUrl(input).endsWith('/close')) {
      return mockSessionActionFetch(input)
    }
    closeBodies.push(
      typeof init?.body === 'string' ? JSON.parse(init.body) : null,
    )
    return Promise.resolve(
      closeBodies.length === 1
        ? Response.json(
            {
              error: 'The child branch has not merged.',
              code: 'unmerged_worktree',
              checks,
            },
            { status: 409 },
          )
        : new Response(null, { status: 204 }),
    )
  })
  vi.stubGlobal('fetch', fetchMock)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('main-checkout-parent', 'Parent session'),
      session(
        childSessionId,
        'Child exporter session',
        'in_progress',
        8,
        'sample project',
        null,
        ['main-checkout-parent'],
      ),
    ],
  })
  act(() => {
    const parentRow = Array.from(
      container.querySelectorAll<HTMLButtonElement>('[data-session-row]'),
    ).find((row) => row.textContent.includes('Parent session'))
    parentRow?.click()
    dispatchKey(window, 'e')
  })
  await act(async () => {
    document
      .querySelector<HTMLButtonElement>('.confirm-dialog-secondary-action')
      ?.click()
    await flushAsyncState()
  })

  const discardButton = Array.from(
    container.querySelectorAll<HTMLButtonElement>(
      '.async-action-toast-stack button',
    ),
  ).find((button) => button.textContent === 'Discard changes…')
  if (discardButton === undefined) {
    throw new Error('The close failure did not offer descendant discard')
  }
  await act(async () => {
    discardButton.click()
    await flushAsyncState()
  })
  const confirmation = document.querySelector<HTMLElement>(
    '.session-discard-confirmation',
  )
  const confirmationSnapshot = () => ({
    sessions: Array.from(
      confirmation?.querySelectorAll(
        '.session-discard-confirmation__worktree > header strong',
      ) ?? [],
      (element) => element.textContent,
    ),
    branches: Array.from(
      confirmation?.querySelectorAll(
        '.session-discard-confirmation__worktree > header code',
      ) ?? [],
      (element) => element.textContent,
    ),
    commits: Array.from(
      confirmation?.querySelectorAll(
        '.session-discard-confirmation__subject',
      ) ?? [],
      (element) => element.textContent,
    ),
  })
  expect(confirmationSnapshot()).toEqual({
    sessions: ['Child exporter session'],
    branches: ['feature/sample-export', '/worktrees/child-feature'],
    commits: ['Add the sample export format'],
  })
  await act(async () => {
    confirmation
      ?.querySelector<HTMLButtonElement>('.confirm-dialog-confirm')
      ?.click()
    await flushAsyncState()
  })

  expect(closeBodies).toEqual([
    { keepWorktree: false, stopAndClose: true, closeChildren: true },
    {
      keepWorktree: false,
      stopAndClose: true,
      closeChildren: true,
      discard: {
        [childSessionId]: {
          path: '/worktrees/child-feature',
          branch: 'feature/sample-export',
          changes: [],
          commits: ['3333333333333333333333333333333333333333'],
        },
      },
    },
  ])
})

it('offers retry and terminal access when a process blocks discard', async () => {
  const clearChecks = {
    path: '/worktrees/sample-process-guard',
    files: ['src/sample.ts'],
    changes: [{ status: 'M', path: 'src/sample.ts' }],
    commits: [],
    branch: 'feature/sample-process-guard',
    merged: true,
    reason: null,
    processes: [],
    commitInspectionUnavailable: false,
    processInspectionUnavailable: false,
    worktrees: [
      {
        sessionId: 'session-process-guard',
        path: '/worktrees/sample-process-guard',
        changes: [{ status: 'M', path: 'src/sample.ts' }],
        commits: [],
        branch: 'feature/sample-process-guard',
        commitInspectionUnavailable: false,
      },
    ],
  }
  const blockedChecks = {
    ...clearChecks,
    processes: [{ pid: 23456, name: 'sample-server' }],
  }
  const closeBodies: unknown[] = []
  const fetchMock = vi.fn<typeof fetch>().mockImplementation((input, init) => {
    if (!requestUrl(input).endsWith('/close')) {
      return mockSessionActionFetch(input)
    }
    closeBodies.push(
      typeof init?.body === 'string'
        ? (JSON.parse(init.body) as unknown)
        : null,
    )
    return Promise.resolve(
      Response.json(
        closeBodies.length === 1
          ? {
              error: 'The worktree contains uncommitted changes.',
              code: 'dirty_worktree',
              checks: clearChecks,
            }
          : {
              error: 'The worktree still has a running process.',
              code: 'worktree_process_guard',
              checks: blockedChecks,
            },
        { status: 409 },
      ),
    )
  })
  vi.stubGlobal('fetch', fetchMock)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-process-guard', 'Review sample process guard')],
  })
  act(() => {
    container.querySelector<HTMLButtonElement>('[data-session-row]')?.click()
    dispatchKey(window, 'e')
  })
  await act(async () => {
    document
      .querySelector<HTMLButtonElement>('.confirm-dialog-confirm')
      ?.click()
    await flushAsyncState()
  })

  const discardButton = Array.from(
    container.querySelectorAll<HTMLButtonElement>(
      '.async-action-toast-stack button',
    ),
  ).find((button) => button.textContent === 'Discard changes…')
  if (discardButton === undefined) {
    throw new Error('The close failure did not offer discard')
  }
  await act(async () => {
    discardButton.click()
    await flushAsyncState()
  })
  await act(async () => {
    document
      .querySelector<HTMLButtonElement>('.confirm-dialog-confirm')
      ?.click()
    await flushAsyncState()
  })

  const blockedAction = Array.from(
    container.querySelectorAll('.async-action-item--toast'),
  ).find(
    (item) =>
      item.querySelector('strong')?.textContent === 'Did not delete worktree',
  )
  const content = blockedAction?.querySelector('.async-action-item-content')
  const controls = blockedAction?.querySelector(
    '.async-action-controls--discard',
  )
  const snapshot = () => ({
    message: content?.textContent ?? null,
    actions: Array.from(
      controls?.querySelectorAll('button') ?? [],
      (button) => button.textContent,
    ),
    closeBodies,
  })
  expect(snapshot()).toEqual({
    message:
      'Did not delete worktreeReview sample process guardRunning in the worktree: 23456 (sample-server). Stop it, then Retry.RetryOpen in terminal',
    actions: ['Retry', 'Open in terminal'],
    closeBodies: [
      { keepWorktree: false, stopAndClose: true, closeChildren: false },
      {
        keepWorktree: false,
        stopAndClose: true,
        closeChildren: false,
        discard: {
          'session-process-guard': {
            path: '/worktrees/sample-process-guard',
            branch: 'feature/sample-process-guard',
            changes: [{ status: 'M', path: 'src/sample.ts' }],
            commits: [],
          },
        },
      },
    ],
  })
})

it('offers a keep-worktree retry after a non-Done session close fails', async () => {
  const message =
    'Branch `sample-branch` is not merged (pull request is open); close the session while keeping its worktree to continue'
  const closeBodies: unknown[] = []
  const fetchMock = vi.fn<typeof fetch>().mockImplementation((input, init) => {
    if (!requestUrl(input).endsWith('/close')) {
      return mockSessionActionFetch(input)
    }
    closeBodies.push(
      typeof init?.body === 'string' ? JSON.parse(init.body) : null,
    )
    return Promise.resolve(
      closeBodies.length === 1
        ? new Response(
            JSON.stringify({
              error: message,
              code: 'unmerged_worktree',
              checks: {
                path: '/worktrees/example-session',
                files: [],
                changes: [],
                commits: [
                  {
                    sha: '1111111111111111111111111111111111111111',
                    subject: 'add example implementation',
                  },
                ],
                branch: 'feature/example-session',
                merged: false,
                reason: 'The example pull request is still open.',
                processes: [],
                commitInspectionUnavailable: false,
                processInspectionUnavailable: false,
                worktrees: [
                  {
                    sessionId: 'session-question',
                    path: '/worktrees/example-session',
                    changes: [],
                    commits: [
                      {
                        sha: '1111111111111111111111111111111111111111',
                        subject: 'add example implementation',
                      },
                    ],
                    commitInspectionUnavailable: false,
                    branch: 'feature/example-session',
                  },
                ],
              },
            }),
            {
              status: 409,
            },
          )
        : new Response(null, { status: 204 }),
    )
  })
  vi.stubGlobal('fetch', fetchMock)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-question', 'Answer a question')],
  })
  act(() => {
    container.querySelector<HTMLButtonElement>('[data-session-row]')?.click()
    dispatchKey(window, 'e')
  })
  await act(async () => {
    document
      .querySelector<HTMLButtonElement>('.confirm-dialog-confirm')
      ?.click()
    await flushAsyncState()
  })
  const initialFailure = {
    error:
      container.querySelector('.load-message.is-error')?.textContent ?? null,
    toast: container.querySelector('.async-action-toast-stack')?.textContent,
  }
  expect(initialFailure).toEqual({
    error: null,
    toast:
      'Close failedAnswer a questionLeft in the worktree: branch not mergedClose anywayKeep worktreeDiscard changes…RetryDetails',
  })
  await act(async () => {
    container
      .querySelector<HTMLButtonElement>(
        '.async-action-toast-stack .async-action-controls button',
      )
      ?.click()
    await flushAsyncState()
  })

  const snapshot = () => ({ initialFailure, closeBodies })
  expect(snapshot()).toEqual({
    initialFailure: {
      error: null,
      toast:
        'Close failedAnswer a questionLeft in the worktree: branch not mergedClose anywayKeep worktreeDiscard changes…RetryDetails',
    },
    closeBodies: [
      { keepWorktree: false, stopAndClose: true, closeChildren: false },
      { keepWorktree: true, stopAndClose: true, closeChildren: false },
    ],
  })
})

it('closes the selected Done session with E without confirmation', async () => {
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockImplementation(mockSessionActionFetch)
  vi.stubGlobal('fetch', fetchMock)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-done', 'Finished session', 'done')],
  })

  clickButton('.done-toggle')
  clickButton('[data-session-row]')
  act(() => {
    dispatchKey(window, 'e')
  })
  await act(async () => {
    await flushAsyncState()
  })

  const closeUrls = fetchMock.mock.calls
    .map(([request]) => requestUrl(request))
    .filter((url) => url.endsWith('/close'))
  expect(closeUrls).toEqual(['/api/sessions/session-done/close'])
})

it.each([
  {
    entry: 'the header Close button',
    action: 'header' as const,
    todoLaterCount: 1,
    expectedTitle: 'Close with a to-do left?',
    expectedDescription:
      'You set this to-do aside for later. Closing ends the session and withdraws it.',
    expectedTodos: ['First task'],
  },
  {
    entry: 'the E shortcut',
    action: 'shortcut' as const,
    todoLaterCount: 1,
    expectedTitle: 'Close with a to-do left?',
    expectedDescription:
      'You set this to-do aside for later. Closing ends the session and withdraws it.',
    expectedTodos: ['First task'],
  },
  {
    entry: 'the command palette',
    action: 'palette' as const,
    todoLaterCount: 1,
    expectedTitle: 'Close with a to-do left?',
    expectedDescription:
      'You set this to-do aside for later. Closing ends the session and withdraws it.',
    expectedTodos: ['First task'],
  },
  {
    entry: 'the header Close button',
    action: 'header' as const,
    todoLaterCount: 3,
    expectedTitle: 'Close with 3 to-dos left?',
    expectedDescription:
      'You set these to-dos aside for later. Closing ends the session and withdraws them.',
    expectedTodos: ['First task', 'Second task', 'Third task'],
  },
  {
    entry: 'the E shortcut',
    action: 'shortcut' as const,
    todoLaterCount: 3,
    expectedTitle: 'Close with 3 to-dos left?',
    expectedDescription:
      'You set these to-dos aside for later. Closing ends the session and withdraws them.',
    expectedTodos: ['First task', 'Second task', 'Third task'],
  },
  {
    entry: 'the command palette',
    action: 'palette' as const,
    todoLaterCount: 3,
    expectedTitle: 'Close with 3 to-dos left?',
    expectedDescription:
      'You set these to-dos aside for later. Closing ends the session and withdraws them.',
    expectedTodos: ['First task', 'Second task', 'Third task'],
  },
])(
  '$entry confirms closing a Done session with $todoLaterCount later to-dos',
  async ({
    action,
    todoLaterCount,
    expectedTitle,
    expectedDescription,
    expectedTodos,
  }) => {
    const fetchMock = vi
      .fn<typeof fetch>()
      .mockImplementation(mockSessionActionFetch)
    vi.stubGlobal('fetch', fetchMock)
    renderApp()
    publishSessions({
      revision: 1,
      sessions: [
        {
          ...session('session-done-with-todos', 'Finished session', 'done'),
          kind: 'Todo',
          todoLaterCount,
          unlistedWaitingItems: [
            {
              kind: 'Todo',
              since: '2035-01-01T00:00:00Z',
              title: 'First task',
            },
            {
              kind: 'Review',
              since: '2035-01-01T00:00:01Z',
              title: 'Review item',
            },
            ...(todoLaterCount === 3
              ? [
                  {
                    kind: 'Todo' as const,
                    since: '2035-01-01T00:00:02Z',
                    title: 'Second task',
                  },
                  {
                    kind: 'Todo' as const,
                    since: '2035-01-01T00:00:03Z',
                    title: 'Third task',
                  },
                ]
              : []),
          ],
        },
      ],
    })
    clickButton('.done-toggle')
    clickButton('[data-session-row]')
    await act(async () => {
      await flushAsyncState()
    })

    if (action === 'header') {
      clickButton('.conversation-close')
    } else if (action === 'shortcut') {
      act(() => {
        dispatchKey(window, 'e')
      })
    } else {
      act(() => {
        dispatchKey(window, 'k', { ctrlKey: true })
      })
      const input = container.querySelector<HTMLInputElement>(
        '[aria-label="Jump to a session, tq task or project, or type > for commands"]',
      )
      if (input === null) throw new Error('Palette input was not rendered')
      await act(async () => {
        await userEvent.type(input, '>Close this session')
        await userEvent.keyboard('{Enter}')
        await flushAsyncState()
      })
    }

    const dialog = document.querySelector<HTMLElement>(
      '.session-close-confirmation',
    )
    expect(
      dialog === null
        ? null
        : {
            title: dialog.querySelector('h2')?.textContent,
            description: dialog.querySelector('.confirm-dialog > p')
              ?.textContent,
            todos: [...dialog.querySelectorAll('[aria-label="To-dos"] li')].map(
              (item) => item.textContent,
            ),
            confirmLabel: dialog.querySelector('.confirm-dialog-confirm')
              ?.textContent,
          },
    ).toEqual({
      title: expectedTitle,
      description: expectedDescription,
      todos: expectedTodos,
      confirmLabel: 'Close session',
    })
    expect(
      fetchMock.mock.calls
        .map(([request]) => requestUrl(request))
        .filter((url) => url.endsWith('/close')),
    ).toEqual([])

    await act(async () => {
      dialog
        ?.querySelector<HTMLButtonElement>('.confirm-dialog-confirm')
        ?.click()
      await flushAsyncState()
    })
    expect(
      fetchMock.mock.calls
        .filter(([request]) =>
          requestUrl(request).endsWith(
            '/sessions/session-done-with-todos/close',
          ),
        )
        .map(([, init]) =>
          typeof init?.body === 'string'
            ? (JSON.parse(init.body) as unknown)
            : null,
        ),
    ).toEqual([
      { keepWorktree: false, stopAndClose: true, closeChildren: false },
    ])
  },
)

it('closes a Done session without closing its child when requested', async () => {
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockImplementation(mockSessionActionFetch)
  vi.stubGlobal('fetch', fetchMock)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('parent-session', 'Finished parent session', 'done'),
      session(
        'child-session',
        'Living child session',
        'in_progress',
        8,
        'sample project',
        null,
        ['parent-session'],
      ),
    ],
  })

  clickButton('.done-toggle')
  clickButton('.done-section [data-session-row]')
  act(() => {
    dispatchKey(window, 'e')
  })

  const confirmation = document.querySelector<HTMLElement>(
    '.session-close-confirmation',
  )
  await act(async () => {
    confirmation
      ?.querySelector<HTMLButtonElement>('.confirm-dialog-confirm')
      ?.click()
    await flushAsyncState()
  })

  const closeBodies = fetchMock.mock.calls
    .filter(([request]) => requestUrl(request).endsWith('/close'))
    .map(([, init]) =>
      typeof init?.body === 'string'
        ? (JSON.parse(init.body) as unknown)
        : null,
    )
  expect(closeBodies).toEqual([
    {
      keepWorktree: false,
      stopAndClose: true,
      closeChildren: false,
    },
  ])
})

it('dismisses non-Done close confirmation from the backdrop', () => {
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockImplementation(mockSessionActionFetch)
  vi.stubGlobal('fetch', fetchMock)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-question', 'Answer a question')],
  })
  act(() => {
    container.querySelector<HTMLButtonElement>('[data-session-row]')?.click()
    dispatchKey(window, 'e')
  })

  const backdrop = document.querySelector<HTMLDivElement>(
    '.confirm-dialog-backdrop',
  )
  act(() => {
    backdrop?.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }))
  })

  const snapshot = () => ({
    confirmationOpen:
      document.querySelector('.session-close-confirmation') !== null,
    closeRequests: fetchMock.mock.calls.filter(([request]) =>
      requestUrl(request).endsWith('/close'),
    ).length,
  })
  expect(snapshot()).toEqual({ confirmationOpen: false, closeRequests: 0 })
})

it.each([
  {
    name: 'Close all',
    action: 'close-all',
    expectedCloseChildren: true,
  },
  {
    name: 'Close only this one',
    action: 'close-only-this-one',
    expectedCloseChildren: false,
  },
  {
    name: 'Enter',
    action: 'enter',
    expectedCloseChildren: false,
  },
  {
    name: 'Cancel',
    action: 'cancel',
    expectedCloseChildren: null,
  },
])(
  'sends the requested child close behavior for $name',
  async ({ action, expectedCloseChildren }) => {
    const fetchMock = vi
      .fn<typeof fetch>()
      .mockImplementation(mockSessionActionFetch)
    vi.stubGlobal('fetch', fetchMock)
    window.history.replaceState(null, '', '/?session=parent-session')
    renderApp()
    publishSessions({
      revision: 1,
      sessions: [
        session('parent-session', 'Parent session', 'in_progress'),
        session(
          'child-session',
          'Child session',
          'in_progress',
          8,
          'sample project',
          null,
          ['parent-session'],
        ),
        {
          ...session(
            'ended-child-session',
            'Ended child session',
            'needs_action',
            8,
            'sample project',
            null,
            ['parent-session'],
          ),
          isEnded: true,
        },
        {
          ...session(
            'archived-child-session',
            'Archived child session',
            'in_progress',
            8,
            'sample project',
            null,
            ['parent-session'],
          ),
          isArchived: true,
        },
      ],
    })

    act(() => {
      dispatchKey(window, 'e')
    })

    const dialog = document.querySelector('.session-close-confirmation')
    if (dialog === null) throw new Error('Expected close confirmation')
    const confirm = dialog.querySelector<HTMLButtonElement>(
      '.confirm-dialog-confirm',
    )
    if (confirm === null) throw new Error('Expected close confirmation action')
    const confirmationSnapshot = () => ({
      children: Array.from(
        dialog.querySelectorAll(
          '.session-close-confirmation-child-sessions li',
        ),
        (row) => row.querySelector('span:first-child')?.textContent ?? '',
      ),
      buttons: Array.from(
        dialog.querySelectorAll<HTMLButtonElement>(
          '.confirm-dialog-actions button',
        ),
        (button) => ({ label: button.textContent, disabled: button.disabled }),
      ),
    })
    expect(confirmationSnapshot()).toEqual({
      children: ['Child session'],
      buttons: [
        { label: 'Cancel', disabled: false },
        { label: 'Close all', disabled: false },
        { label: 'Close only this one', disabled: false },
      ],
    })

    await act(async () => {
      if (action === 'close-all') {
        dialog
          .querySelector<HTMLButtonElement>('.confirm-dialog-secondary-action')
          ?.click()
      } else if (action === 'close-only-this-one') {
        confirm.click()
      } else if (action === 'enter') {
        await userEvent.keyboard('{Enter}')
      } else {
        dialog
          .querySelector<HTMLButtonElement>('.confirm-dialog-cancel')
          ?.click()
      }
      await flushAsyncState()
    })

    const closeBody = fetchMock.mock.calls
      .filter(([request]) => requestUrl(request).endsWith('/close'))
      .map(([, init]) =>
        typeof init?.body === 'string'
          ? (JSON.parse(init.body) as unknown)
          : null,
      )
    const result = () => ({
      closeBody,
      confirmationOpen:
        document.querySelector('.session-close-confirmation') !== null,
    })
    expect(result()).toEqual({
      closeBody:
        expectedCloseChildren === null
          ? []
          : [
              {
                keepWorktree: false,
                stopAndClose: true,
                closeChildren: expectedCloseChildren,
              },
            ],
      confirmationOpen: false,
    })
  },
)

it('keeps session shortcuts from acting behind close confirmation', () => {
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockImplementation(mockSessionActionFetch)
  vi.stubGlobal('fetch', fetchMock)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-question', 'Answer a question')],
  })
  act(() => {
    container.querySelector<HTMLButtonElement>('[data-session-row]')?.click()
    dispatchKey(window, 'e')
  })
  const dialog = document.querySelector('.session-close-confirmation')

  act(() => {
    if (dialog !== null) dispatchKey(dialog, 'l')
  })
  const laterMenuOpen = document.querySelector('.later-menu') !== null
  act(() => {
    if (dialog !== null) dispatchKey(dialog, 'Escape')
  })

  const snapshot = () => ({
    laterMenuOpen,
    laterMenuAfterCancel: document.querySelector('.later-menu') !== null,
    confirmationOpen:
      document.querySelector('.session-close-confirmation') !== null,
    closeRequests: fetchMock.mock.calls.filter(([request]) =>
      requestUrl(request).endsWith('/close'),
    ).length,
  })
  expect(snapshot()).toEqual({
    laterMenuOpen: false,
    laterMenuAfterCancel: false,
    confirmationOpen: false,
    closeRequests: 0,
  })
})

it('keeps the Done close shortcut inactive while Activity is open', async () => {
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockImplementation(mockSessionActionFetch)
  vi.stubGlobal('fetch', fetchMock)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-done-a', 'First finished session', 'done'),
      session('session-done-b', 'Second finished session', 'done'),
    ],
  })

  clickButton('.done-toggle')
  const firstRow = Array.from(
    container.querySelectorAll<HTMLButtonElement>('[data-session-row]'),
  ).find((row) => row.textContent.includes('First finished session'))
  if (firstRow === undefined) {
    throw new Error('First Done session was not rendered')
  }
  act(() => {
    firstRow.click()
  })
  act(() => {
    dispatchKey(window, 'e')
  })
  await act(async () => {
    await flushAsyncState()
  })

  const secondRow = Array.from(
    container.querySelectorAll<HTMLButtonElement>('[data-session-row]'),
  ).find((row) => row.textContent.includes('Second finished session'))
  if (secondRow === undefined) {
    throw new Error('Second Done session was not rendered')
  }
  act(() => {
    secondRow.click()
  })
  const activityButton = container.querySelector<HTMLButtonElement>(
    '.async-action-activity-button',
  )
  if (activityButton === null) {
    throw new Error('Activity button was not rendered')
  }
  act(() => {
    activityButton.click()
  })
  act(() => {
    dispatchKey(window, 'e')
  })

  const snapshot = () => ({
    activityOpen: document.querySelector('.async-action-activity') !== null,
    selectedSession:
      container.querySelector<HTMLElement>(
        '[data-session-row][aria-current="true"] .session-title',
      )?.textContent ?? null,
    closeUrls: fetchMock.mock.calls
      .map(([request]) => requestUrl(request))
      .filter((url) => url.endsWith('/close')),
  })
  expect(snapshot()).toEqual({
    activityOpen: true,
    selectedSession: 'Second finished session',
    closeUrls: ['/api/sessions/session-done-a/close'],
  })
})

it('confirms closing a non-Done session from the Inbox shortcut', async () => {
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockImplementation(mockSessionActionFetch)
  vi.stubGlobal('fetch', fetchMock)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-question', 'Answer a question', 'needs_action'),
    ],
  })

  act(() => {
    container.querySelector<HTMLButtonElement>('[data-session-row]')?.click()
    dispatchKey(window, 'e')
  })

  const dialog = document.querySelector('.session-close-confirmation')
  const getDialogSnapshot = () => ({
    title: dialog?.querySelector('h2')?.textContent,
    description: dialog?.querySelector('.confirm-dialog > p')?.textContent,
    stateAndSession: dialog?.querySelector(
      '.session-close-confirmation-session',
    )?.textContent,
    confirmLabel: dialog?.querySelector('.confirm-dialog-confirm')?.textContent,
  })
  expect(getDialogSnapshot()).toEqual({
    title: 'Close without answering?',
    description:
      'It is waiting for your answer to a question. Closing ends the session, and the question stays unanswered.',
    stateAndSession: 'QuestionAnswer a question',
    confirmLabel: 'Close session',
  })
  expect(
    fetchMock.mock.calls
      .map(([request]) => requestUrl(request))
      .filter((url) => url.endsWith('/close')),
  ).toEqual([])

  act(() => {
    if (dialog !== null) dispatchKey(dialog, 'Enter')
  })
  const closeConfirmationSnapshot = () => ({
    confirmationOpen:
      document.querySelector('.session-close-confirmation') !== null,
    toast: (
      document.querySelector('.async-action-toast-stack')?.textContent ?? ''
    ).trim(),
    rowStatus:
      document.querySelector('.inbox-item-closing')?.textContent ?? null,
  })
  expect(closeConfirmationSnapshot()).toEqual({
    confirmationOpen: false,
    toast: 'Closing sessionAnswer a question',
    rowStatus: 'Closing…',
  })
  await act(async () => {
    await flushAsyncState()
  })

  expect(
    fetchMock.mock.calls
      .map(([request]) => requestUrl(request))
      .filter((url) => url.endsWith('/close')),
  ).toEqual(['/api/sessions/session-question/close'])
  expect(
    fetchMock.mock.calls
      .filter(([request]) => requestUrl(request).endsWith('/close'))
      .map(([, init]) =>
        typeof init?.body === 'string'
          ? (JSON.parse(init.body) as unknown)
          : null,
      ),
  ).toEqual([{ keepWorktree: false, stopAndClose: true, closeChildren: false }])
})

it('cancels closing a non-Done session with Escape', () => {
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockImplementation(mockSessionActionFetch)
  vi.stubGlobal('fetch', fetchMock)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-proposal', 'Choose a proposal', 'needs_action'),
    ],
  })

  act(() => {
    container.querySelector<HTMLButtonElement>('[data-session-row]')?.click()
    dispatchKey(window, 'e')
  })
  const dialog = document.querySelector('.session-close-confirmation')
  act(() => {
    if (dialog !== null) dispatchKey(dialog, 'Escape')
  })

  const getSnapshot = () => ({
    dialogOpen: document.querySelector('.session-close-confirmation') !== null,
    closeUrls: fetchMock.mock.calls
      .map(([request]) => requestUrl(request))
      .filter((url) => url.endsWith('/close')),
  })
  expect(getSnapshot()).toEqual({ dialogOpen: false, closeUrls: [] })
})

it('offers a guarded close action for a non-Done desktop session', async () => {
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockImplementation(mockSessionActionFetch)
  vi.stubGlobal('fetch', fetchMock)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-review', 'Review a request', 'needs_action')],
  })
  clickButton('.repository-nav .nav-row-button:has([title="Review a request"])')
  await act(async () => {
    await flushAsyncState()
  })

  act(() => {
    container.querySelector<HTMLButtonElement>('.conversation-more')?.click()
  })
  act(() => {
    document
      .querySelector<HTMLDivElement>('.conversation-actions-menu-close')
      ?.click()
  })

  expect(
    document.querySelector('.session-close-confirmation') !== null,
  ).toEqual(true)
  expect(
    fetchMock.mock.calls
      .map(([request]) => requestUrl(request))
      .filter((url) => url.endsWith('/close')),
  ).toEqual([])
})

it('offers a guarded close action at the bottom of the mobile menu', async () => {
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockImplementation(mockSessionActionFetch)
  vi.stubGlobal('fetch', fetchMock)
  renderMobileApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-mobile', 'Answer a question', 'needs_action')],
  })
  openConversationFromItem()
  await act(async () => {
    await flushAsyncState()
  })

  await clickMobileSessionAction('Close session…')

  const getSnapshot = () => ({
    title: document.querySelector('.session-close-confirmation h2')
      ?.textContent,
    closeUrls: fetchMock.mock.calls
      .map(([request]) => requestUrl(request))
      .filter((url) => url.endsWith('/close')),
  })
  expect(getSnapshot()).toEqual({
    title: 'Close without answering?',
    closeUrls: [],
  })
})

it('shows and runs Close in a Done conversation header', async () => {
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockImplementation(mockSessionActionFetch)
  vi.stubGlobal('fetch', fetchMock)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-active', 'Active session', 'needs_action'),
      session('session-done', 'Finished session', 'done'),
    ],
  })

  clickButton('.done-toggle')
  act(() => {
    container
      .querySelectorAll<HTMLButtonElement>('[data-session-row]')[0]
      ?.click()
  })
  await act(async () => {
    await flushAsyncState()
  })
  expect(container.querySelector('.conversation-close')).toBeNull()

  act(() => {
    container
      .querySelectorAll<HTMLButtonElement>('[data-session-row]')[1]
      ?.click()
  })
  await act(async () => {
    await flushAsyncState()
  })
  const closeButton = container.querySelector<HTMLButtonElement>(
    '.conversation-close',
  )
  await act(async () => {
    closeButton?.click()
    await flushAsyncState()
  })

  const snapshot = () => ({
    closeButtonText: closeButton?.textContent,
    closeUrls: fetchMock.mock.calls
      .map(([request]) => requestUrl(request))
      .filter((url) => url.endsWith('/close')),
  })
  expect(snapshot()).toEqual({
    closeButtonText: 'Close',
    closeUrls: ['/api/sessions/session-done/close'],
  })
})

it.each([
  {
    outcome: 'asks before closing',
    category: 'later' as const,
    sectionToggle: '.later-collapsed-row',
    expected: { confirmationOpen: true, closeUrls: [] },
  },
  {
    outcome: 'closes without asking',
    category: 'done' as const,
    sectionToggle: '.done-toggle',
    expected: {
      confirmationOpen: false,
      closeUrls: ['/api/sessions/session-open/close'],
    },
  },
])(
  '$outcome a $category conversation shown beside the list from the command palette',
  async ({ category, sectionToggle, expected }) => {
    const fetchMock = vi
      .fn<typeof fetch>()
      .mockImplementation(mockSessionActionFetch)
    vi.stubGlobal('fetch', fetchMock)
    renderApp()
    publishSessions({
      revision: 1,
      sessions: [session('session-open', 'Open work', category)],
    })
    clickButton(sectionToggle)
    clickButton('[data-session-row]')
    await act(async () => {
      await flushAsyncState()
    })

    act(() => {
      dispatchKey(window, 'k', { ctrlKey: true })
    })
    const input = container.querySelector<HTMLInputElement>(
      '[aria-label="Jump to a session, tq task or project, or type > for commands"]',
    )
    if (input === null) throw new Error('Palette input was not rendered')
    await act(async () => {
      await userEvent.type(input, '>Close this session')
      await userEvent.keyboard('{Enter}')
      await flushAsyncState()
    })

    const snapshot = () => ({
      confirmationOpen:
        document.querySelector('.session-close-confirmation') !== null,
      closeUrls: fetchMock.mock.calls
        .map(([request]) => requestUrl(request))
        .filter((url) => url.endsWith('/close')),
    })
    expect(snapshot()).toEqual(expected)
  },
)

it('does not offer Close this session on an Inbox item screen', async () => {
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>().mockImplementation(mockSessionActionFetch),
  )
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-item', 'Answer a question', 'needs_action')],
  })
  clickButton('[data-session-row]')
  await act(async () => {
    await flushAsyncState()
  })

  act(() => {
    dispatchKey(window, 'k', { ctrlKey: true })
  })
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Jump to a session, tq task or project, or type > for commands"]',
  )
  if (input === null) throw new Error('Palette input was not rendered')
  await act(async () => {
    await userEvent.type(input, '>close')
  })

  const snapshot = () => ({
    itemPaneOpen: container.querySelector('.inbox-item-pane') !== null,
    commands: Array.from(
      container.querySelectorAll('.command-palette-item strong'),
    ).map((title) => title.textContent),
  })
  expect(snapshot()).toEqual({
    itemPaneOpen: true,
    commands: ['Close all done'],
  })
})

it('does not start a second close batch while the first is pending', async () => {
  const closeRequest = {
    resolve: null as ((response: Response) => void) | null,
  }
  const fetchMock = vi.fn<typeof fetch>().mockImplementation((input) =>
    requestUrl(input).endsWith('/close')
      ? new Promise<Response>((resolve) => {
          closeRequest.resolve = resolve
        })
      : mockSessionActionFetch(input),
  )
  vi.stubGlobal('fetch', fetchMock)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-pending-close', 'Pending close', 'done')],
  })

  async function openAndRunCloseCommand() {
    act(() => {
      dispatchKey(window, 'k', { ctrlKey: true })
    })
    const input = container.querySelector<HTMLInputElement>(
      '[aria-label="Jump to a session, tq task or project, or type > for commands"]',
    )
    if (input === null) throw new Error('Palette input was not rendered')
    await act(async () => {
      await userEvent.type(input, '>Close all done')
      await userEvent.keyboard('{Enter}')
    })
  }

  await openAndRunCloseCommand()
  await openAndRunCloseCommand()
  const urlsBeforeCompletion = fetchMock.mock.calls
    .map(([request]) => requestUrl(request))
    .filter((url) => url.endsWith('/close'))
  const resolveClose = closeRequest.resolve
  if (resolveClose === null) throw new Error('Close request was not started')
  await act(async () => {
    resolveClose(new Response(null, { status: 204 }))
    await flushAsyncState()
  })

  expect(urlsBeforeCompletion).toEqual([
    '/api/sessions/session-pending-close/close',
  ])
})

it('queues a Close action for another Done session while one is pending', async () => {
  const closeResolvers = new Map<string, (response: Response) => void>()
  const fetchMock = vi.fn<typeof fetch>().mockImplementation((input) => {
    const url = requestUrl(input)
    return url.endsWith('/close')
      ? new Promise<Response>((resolve) => {
          closeResolvers.set(url, resolve)
        })
      : mockSessionActionFetch(input)
  })
  vi.stubGlobal('fetch', fetchMock)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-done-a', 'First finished session', 'done'),
      session('session-done-b', 'Second finished session', 'done'),
    ],
  })

  async function selectDoneSession(index: number) {
    act(() => {
      container
        .querySelectorAll<HTMLButtonElement>('[data-session-row]')
        [index]?.click()
    })
    await act(async () => {
      await flushAsyncState()
    })
  }

  async function closeSelectedSession() {
    await act(async () => {
      container.querySelector<HTMLButtonElement>('.conversation-close')?.click()
      await flushAsyncState()
    })
  }

  clickButton('.done-toggle')
  await selectDoneSession(0)
  await closeSelectedSession()
  await selectDoneSession(1)
  await closeSelectedSession()

  const closeUrls = () =>
    fetchMock.mock.calls
      .map(([request]) => requestUrl(request))
      .filter((url) => url.endsWith('/close'))
  expect(closeUrls()).toEqual(['/api/sessions/session-done-a/close'])

  const resolveFirstClose = closeResolvers.get(
    '/api/sessions/session-done-a/close',
  )
  if (resolveFirstClose === undefined)
    throw new Error('First close request was not started')
  await act(async () => {
    resolveFirstClose(new Response(null, { status: 204 }))
    await flushAsyncState()
  })
  expect(closeUrls()).toEqual([
    '/api/sessions/session-done-a/close',
    '/api/sessions/session-done-b/close',
  ])

  const resolveSecondClose = closeResolvers.get(
    '/api/sessions/session-done-b/close',
  )
  if (resolveSecondClose === undefined)
    throw new Error('Second close request was not started')
  await act(async () => {
    resolveSecondClose(new Response(null, { status: 204 }))
    await flushAsyncState()
  })
})

it('opens Later with L and selects a preset with its number key', async () => {
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockImplementation(mockSessionActionFetch)
  vi.stubGlobal('fetch', fetchMock)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-a', 'First session')],
  })

  await act(async () => {
    dispatchKey(window, 'l')
    await new Promise((resolve) => window.setTimeout(resolve, 0))
  })
  const menuItems = Array.from(
    container.querySelectorAll<HTMLElement>('[role="menuitem"]'),
    (item) => item.textContent,
  )
  await act(async () => {
    dispatchKey(window, '3')
    await flushAsyncState()
  })

  const snapshot = () => ({
    menuItems,
    requests: fetchMock.mock.calls.filter(([input]) =>
      ['/api/sessions/later-options', '/api/sessions/session-a/later'].includes(
        requestUrl(input),
      ),
    ),
  })

  expect(snapshot()).toEqual({
    menuItems: [
      'In 1 hour16:001',
      'This evening19:002',
      'TomorrowTue 9:003',
      'Next weekMon 3/114',
      'Until it changesnext activity5',
      'Until something else is done…A tq task, issue, PR or session6',
    ],
    requests: [
      ['/api/sessions/later-options'],
      [
        '/api/sessions/session-a/later',
        {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: '{"preset":"tomorrow","expectedDeadline":"2030-03-05T09:00:00Z"}',
        },
      ],
    ],
  })
})

it('renders candidate metadata and saves selected wait references', async () => {
  const candidates = {
    related: [
      {
        kind: 'task',
        reference: 'fixture-target-task',
        title: 'Complete a sample dependency',
        state: 'in_progress',
        isResolved: false,
        number: 43,
        priority: 1,
        parentTaskNumber: 48,
      },
      {
        kind: 'task',
        reference: 'fixture-child-task',
        title: 'Review a child session',
        state: 'todo',
        isResolved: false,
      },
      {
        kind: 'issue',
        reference: 'https://github.com/example-org/sample-repo/issues/29',
        title: 'Track a sample concern',
        state: 'open',
        isResolved: false,
      },
    ],
    search: [],
  }
  const fetchMock = vi.fn<typeof fetch>((input, init) => {
    if (requestUrl(input) === '/api/sessions/session-a/wait-candidates') {
      return Promise.resolve(jsonResponse(candidates))
    }
    if (
      requestUrl(input) === '/api/sessions/session-a/later' &&
      init?.method === 'POST'
    ) {
      return Promise.resolve(new Response(null, { status: 204 }))
    }
    return mockSessionActionFetch(input)
  })
  vi.stubGlobal('fetch', fetchMock)
  const currentSession = {
    ...session('session-a', 'Prepare a sample feature'),
    task: {
      id: 'fixture-current-task',
      number: 41,
      title: 'Prepare a sample feature',
      priority: null,
    },
  }
  const childSession = {
    ...session(
      'session-b',
      'Review a child session',
      'in_progress',
      8,
      'sample project',
      { id: 'session-a', title: 'Prepare a sample feature' },
    ),
    task: {
      id: 'fixture-child-task',
      number: 42,
      title: 'Review a child session',
      priority: null,
    },
  }
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [currentSession, childSession],
  })

  await act(async () => {
    dispatchKey(window, 'l')
    await flushAsyncState()
  })
  await act(async () => {
    dispatchKey(window, '6')
    await flushAsyncState()
  })

  const candidateRows = Array.from(
    container.querySelectorAll<HTMLElement>('.wait-palette-row[role="option"]'),
    (row) => ({
      title: row.getAttribute('aria-label'),
      detail:
        row.querySelector('.wait-palette-row-detail')?.textContent ?? null,
    }),
  )
  expect(candidateRows).toEqual([
    {
      title: 'tq-43 Complete a sample dependency',
      detail: 'tq task · P1 · subtask of tq-48 · waits until it is closed',
    },
    {
      title: 'issue #29 Track a sample concern',
      detail: 'issue · waits until it is closed',
    },
    { title: 'Review a child session', detail: null },
  ])
  const taskRow = Array.from(
    container.querySelectorAll<HTMLElement>('.wait-palette-row[role="option"]'),
  ).find(
    (row) =>
      row
        .getAttribute('aria-label')
        ?.endsWith('Complete a sample dependency') === true,
  )
  if (taskRow === undefined) {
    throw new Error('The related task candidate was not rendered')
  }
  await act(async () => {
    taskRow.click()
    await flushAsyncState()
  })
  await act(async () => {
    const waitButton =
      container.querySelector<HTMLButtonElement>('.wait-palette-wait')
    if (waitButton === null) throw new Error('Wait action was not rendered')
    waitButton.click()
    await flushAsyncState()
  })

  const snapshot = () => ({
    focusReturnedToMain:
      document.activeElement === container.querySelector('.agent-watch-main'),
    paletteOpen: container.querySelector('.wait-palette') !== null,
    requests: fetchMock.mock.calls.filter(([input, init]) => {
      const url = requestUrl(input)
      return (
        url.includes('/wait-candidates') ||
        (url === '/api/sessions/session-a/later' && init?.method === 'POST')
      )
    }),
  })
  expect(snapshot()).toEqual({
    focusReturnedToMain: true,
    paletteOpen: false,
    requests: [
      ['/api/sessions/session-a/wait-candidates'],
      [
        '/api/sessions/session-a/later',
        {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: '{"preset":"until_done","targets":["fixture-target-task"]}',
        },
      ],
    ],
  })
})

it('omits same-task sessions from search and counts task-wide Later sessions', async () => {
  const fetchMock = vi.fn<typeof fetch>((input) => {
    if (requestUrl(input).includes('/wait-candidates')) {
      return Promise.resolve(
        jsonResponse({
          related: [
            {
              kind: 'task',
              reference: 'fixture-target-task',
              title: 'Complete a sample dependency',
              state: 'todo',
              isResolved: false,
              number: 43,
            },
          ],
          search: [],
        }),
      )
    }
    return mockSessionActionFetch(input)
  })
  vi.stubGlobal('fetch', fetchMock)
  window.localStorage.removeItem('agentWatchRecentSessionIds')
  const currentSession = {
    ...session('session-current', 'Prepare the sample release'),
    task: {
      id: 'fixture-current-task',
      number: 41,
      title: 'Prepare the sample release',
      priority: null,
    },
  }
  const matchingSession = {
    ...session('session-matching', 'Review the sample release', 'in_progress'),
    task: currentSession.task,
  }
  const pausedSession = {
    ...session('session-paused', 'Finish the sample release', 'done'),
    isPaused: true,
    activityStatus: 'stopped' as const,
    task: currentSession.task,
  }
  const unrelatedSession = {
    ...session('session-unrelated', 'Sample unrelated session'),
    task: {
      id: 'fixture-other-task',
      number: 42,
      title: 'Sample unrelated task',
      priority: null,
    },
  }
  const endedSession = {
    ...session('session-ended', 'Ended sample session', 'in_progress'),
    isEnded: true,
    task: currentSession.task,
  }
  const archivedSession = {
    ...session('session-archived', 'Archived sample session', 'in_progress'),
    isArchived: true,
    task: currentSession.task,
  }
  const closedSession = {
    ...session('session-closed', 'Closed sample session', 'in_progress'),
    isClosed: true,
    task: currentSession.task,
  }
  const sweepSignaledSession = {
    ...session('session-sweep-signaled', 'Stopping sample session'),
    isSweepSignaled: true,
    task: currentSession.task,
  }
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      currentSession,
      matchingSession,
      pausedSession,
      unrelatedSession,
      endedSession,
      archivedSession,
      closedSession,
      sweepSignaledSession,
    ],
  })

  await act(async () => {
    dispatchKey(window, 'l')
    await flushAsyncState()
  })
  await act(async () => {
    dispatchKey(window, '6')
    await flushAsyncState()
  })
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Search sessions, tasks, issues, and pull requests"]',
  )
  if (input === null) throw new Error('WaitPalette search was not rendered')
  const valueSetter = Reflect.getOwnPropertyDescriptor(
    HTMLInputElement.prototype,
    'value',
  )?.set
  if (valueSetter === undefined) throw new Error('Input value setter not found')
  await act(async () => {
    Reflect.apply(valueSetter, input, ['sample'])
    input.dispatchEvent(new Event('input', { bubbles: true }))
    await new Promise<void>((resolve) => window.setTimeout(resolve, 200))
    await flushAsyncState()
  })

  const snapshot = () => ({
    matchingTitles: Array.from(
      container.querySelectorAll(
        '.wait-palette-group[aria-label="SESSIONS"] .wait-palette-row[role="option"]',
      ),
      (row) => row.getAttribute('aria-label'),
    ),
  })
  expect(snapshot()).toEqual({
    matchingTitles: ['Sample unrelated session'],
  })

  const taskRow = Array.from(
    container.querySelectorAll<HTMLElement>('.wait-palette-row[role="option"]'),
  ).find(
    (row) =>
      row
        .getAttribute('aria-label')
        ?.endsWith('Complete a sample dependency') === true,
  )
  if (taskRow === undefined) {
    throw new Error('The target tq task was not rendered')
  }
  await act(async () => {
    taskRow.click()
    await flushAsyncState()
  })

  const summary = Array.from(
    container.querySelectorAll('.wait-palette-summary p'),
    (line) => line.textContent,
  )
  expect(summary).toEqual([
    'Waits until tq-43 is closed',
    'Saved on tq-41, so all 3 of its sessions go to Later.',
  ])
})

it('omits resolved work and done sessions from WaitPalette candidates', async () => {
  const candidates = {
    related: [
      {
        kind: 'task',
        reference: 'fixture-related-task',
        title: 'Complete a sample dependency',
        state: 'in_progress',
        isResolved: false,
      },
      {
        kind: 'task',
        reference: 'fixture-resolved-task',
        title: 'Finish an old dependency',
        state: 'done',
        isResolved: true,
      },
    ],
    search: [
      {
        kind: 'pull_request',
        reference: 'https://github.com/example-org/sample-repo/pull/37',
        title: 'Merge the sample update',
        state: 'merged',
        isResolved: true,
      },
      {
        kind: 'issue',
        reference: 'https://github.com/example-org/sample-repo/issues/42',
        title: 'Track a sample concern',
        state: 'open',
        isResolved: false,
      },
    ],
  }
  const fetchMock = vi.fn<typeof fetch>((input) => {
    if (requestUrl(input).includes('/wait-candidates')) {
      return Promise.resolve(jsonResponse(candidates))
    }
    return mockSessionActionFetch(input)
  })
  vi.stubGlobal('fetch', fetchMock)
  window.localStorage.setItem(
    'agentWatchRecentSessionIds',
    JSON.stringify(['session-recent-done', 'session-recent-active']),
  )
  const currentSession = {
    ...session('session-current', 'Prepare the sample release'),
    task: {
      id: 'fixture-current-task',
      number: 41,
      title: 'Prepare the sample release',
      priority: null,
    },
  }
  const relatedDoneSession = {
    ...session(
      'session-related-done',
      'Finish a sample child session',
      'done',
      8,
      'sample project',
      { id: 'session-current', title: 'Prepare the sample release' },
    ),
    task: {
      id: 'fixture-related-done-task',
      number: 42,
      title: 'Finish a sample child session',
      priority: null,
    },
  }
  const recentDoneSession = session(
    'session-recent-done',
    'Finish a recent sample session',
    'done',
  )
  const recentActiveSession = session(
    'session-recent-active',
    'Recent active session',
    'in_progress',
  )
  const matchingDoneSession = session(
    'session-matching-done',
    'Finish a sample search session',
    'done',
  )
  const matchingActiveSession = session(
    'session-matching-active',
    'Sample active search session',
    'in_progress',
  )
  const linkedToClosedTaskSession = {
    ...session(
      'session-closed-task',
      'Sample session with a closed task',
      'in_progress',
    ),
    task: {
      id: 'fixture-closed-task',
      number: 43,
      title: 'Finish a sample task',
      priority: null,
      isClosed: true,
    },
  }
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      currentSession,
      relatedDoneSession,
      recentDoneSession,
      recentActiveSession,
      matchingDoneSession,
      matchingActiveSession,
      linkedToClosedTaskSession,
    ],
  })

  await act(async () => {
    dispatchKey(window, 'l')
    await flushAsyncState()
  })
  await act(async () => {
    dispatchKey(window, '6')
    await flushAsyncState()
  })
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Search sessions, tasks, issues, and pull requests"]',
  )
  if (input === null) throw new Error('WaitPalette search was not rendered')
  const valueSetter = Reflect.getOwnPropertyDescriptor(
    HTMLInputElement.prototype,
    'value',
  )?.set
  if (valueSetter === undefined) throw new Error('Input value setter not found')
  await act(async () => {
    Reflect.apply(valueSetter, input, ['sample'])
    input.dispatchEvent(new Event('input', { bubbles: true }))
    await new Promise<void>((resolve) => window.setTimeout(resolve, 200))
    await flushAsyncState()
  })

  const snapshot = () => ({
    candidateTitles: Array.from(
      container.querySelectorAll('.wait-palette-row[role="option"]'),
      (row) => row.getAttribute('aria-label'),
    ),
  })
  expect(snapshot()).toEqual({
    candidateTitles: [
      'Complete a sample dependency',
      'issue #42 Track a sample concern',
      'Sample active search session',
      // Matched by its project name, as in the ⌘K list.
      'Recent active session',
    ],
  })
})

it.each([
  {
    name: 'a title word',
    typed: 'sample',
    requested: 'sample',
    found: ['tq-44 Find a sample task'],
  },
  {
    name: 'the displayed task number',
    typed: 'tq-44',
    requested: '44',
    found: ['tq-44 Find a sample task'],
  },
  {
    name: 'text only tq matched',
    typed: 'tq',
    requested: 'tq',
    found: ['tq-44 Find a sample task'],
  },
])('shows the WaitPalette task match for $name', async (query) => {
  const candidates = {
    related: [],
    search: [
      {
        kind: 'task',
        reference: 'fixture-search-task',
        title: 'Find a sample task',
        state: 'todo',
        isResolved: false,
        number: 44,
      },
    ],
  }
  const fetchMock = vi.fn<typeof fetch>((input) => {
    if (
      requestUrl(input).startsWith('/api/sessions/session-a/wait-candidates')
    ) {
      const hasQuery = new URL(
        requestUrl(input),
        'http://localhost',
      ).searchParams.has('q')
      return Promise.resolve(
        jsonResponse({
          related: [],
          search: hasQuery ? candidates.search : [],
        }),
      )
    }
    return mockSessionActionFetch(input)
  })
  vi.stubGlobal('fetch', fetchMock)
  const currentSession = {
    ...session('session-a', 'Prepare a sample feature'),
    task: {
      id: 'fixture-current-task',
      number: 41,
      title: 'Prepare a sample feature',
      priority: null,
    },
  }
  renderApp()
  publishSessions({ revision: 1, sessions: [currentSession] })

  await act(async () => {
    dispatchKey(window, 'l')
    await flushAsyncState()
  })
  await act(async () => {
    dispatchKey(window, '6')
    await flushAsyncState()
  })

  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Search sessions, tasks, issues, and pull requests"]',
  )
  if (input === null) throw new Error('WaitPalette search was not rendered')
  const valueSetter = Reflect.getOwnPropertyDescriptor(
    HTMLInputElement.prototype,
    'value',
  )?.set
  if (valueSetter === undefined) throw new Error('Input value setter not found')
  await act(async () => {
    Reflect.apply(valueSetter, input, [query.typed])
    input.dispatchEvent(new Event('input', { bubbles: true }))
    await new Promise<void>((resolve) => window.setTimeout(resolve, 200))
    await flushAsyncState()
  })

  const snapshot = () => ({
    candidateTitles: Array.from(
      container.querySelectorAll('.wait-palette-row[role="option"]'),
      (row) => row.getAttribute('aria-label'),
    ),
    requests: fetchMock.mock.calls
      .map(([request]) => requestUrl(request))
      .filter((url) => url.includes('/wait-candidates')),
  })
  expect(snapshot()).toEqual({
    candidateTitles: query.found,
    requests: [
      '/api/sessions/session-a/wait-candidates',
      `/api/sessions/session-a/wait-candidates?q=${query.requested}`,
    ],
  })
})

it('filters to tq tasks when the search starts with #', async () => {
  const fetchMock = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.startsWith('/api/sessions/session-current/wait-candidates')) {
      const hasQuery = new URL(url, 'http://localhost').searchParams.has('q')
      return Promise.resolve(
        jsonResponse({
          related: [
            {
              kind: 'task',
              reference: 'fixture-related-task',
              title: 'Sketch an imaginary plan',
              state: 'todo',
              isResolved: false,
            },
            {
              kind: 'issue',
              reference:
                'https://github.com/fictional-team/paper-boat/issues/97',
              title: 'Build an imaginary tracker',
              state: 'open',
              isResolved: false,
            },
          ],
          search: hasQuery
            ? [
                {
                  kind: 'task',
                  reference: 'fixture-search-task',
                  title: 'Inspect an imaginary task',
                  state: 'todo',
                  isResolved: false,
                },
              ]
            : [],
        }),
      )
    }
    return mockSessionActionFetch(input)
  })
  vi.stubGlobal('fetch', fetchMock)
  const currentSession = {
    ...session('session-current', 'Prepare an imagined feature'),
    task: {
      id: 'fixture-current-task',
      number: 41,
      title: 'Prepare an imagined feature',
      priority: null,
    },
  }
  const matchingSession = {
    ...session('session-matching', 'Imagined active session'),
    task: {
      id: 'fixture-matching-task',
      number: 42,
      title: 'Imagined active task',
      priority: null,
    },
  }
  renderApp()
  publishSessions({ revision: 1, sessions: [currentSession, matchingSession] })

  await act(async () => {
    dispatchKey(window, 'l')
    await flushAsyncState()
  })
  await act(async () => {
    dispatchKey(window, '6')
    await flushAsyncState()
  })
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Search sessions, tasks, issues, and pull requests"]',
  )
  if (input === null) throw new Error('WaitPalette search was not rendered')
  const valueSetter = Reflect.getOwnPropertyDescriptor(
    HTMLInputElement.prototype,
    'value',
  )?.set
  if (valueSetter === undefined) throw new Error('Input value setter not found')
  await act(async () => {
    Reflect.apply(valueSetter, input, ['#imaginary'])
    input.dispatchEvent(new Event('input', { bubbles: true }))
    await new Promise<void>((resolve) => window.setTimeout(resolve, 200))
    await flushAsyncState()
  })

  const snapshot = () => ({
    groups: Array.from(
      container.querySelectorAll<HTMLElement>('.wait-palette-group'),
      (group) => ({
        title: group.getAttribute('aria-label'),
        candidateNames: Array.from(
          group.querySelectorAll<HTMLElement>(
            '.wait-palette-row[role="option"]',
          ),
          (row) => row.getAttribute('aria-label'),
        ),
      }),
    ),
    filterHint:
      container.querySelector('.wait-palette-filter-hint')?.textContent ?? null,
    requests: fetchMock.mock.calls
      .map(([request]) => requestUrl(request))
      .filter((url) => url.includes('/wait-candidates')),
  })
  expect(snapshot()).toEqual({
    groups: [
      {
        title: 'TQ TASKS',
        candidateNames: [
          'Sketch an imaginary plan',
          'Inspect an imaginary task',
        ],
      },
    ],
    filterHint: '# tq task',
    requests: [
      '/api/sessions/session-current/wait-candidates',
      '/api/sessions/session-current/wait-candidates?q=imaginary',
    ],
  })
})

it('keeps the selection and palette open when saving wait conditions fails', async () => {
  const candidates = {
    related: [
      {
        kind: 'task',
        reference: 'fixture-target-task',
        title: 'Complete a sample dependency',
        state: 'in_progress',
        isResolved: false,
      },
    ],
    search: [],
  }
  const fetchMock = vi.fn<typeof fetch>((input, init) => {
    if (requestUrl(input) === '/api/sessions/session-a/wait-candidates') {
      return Promise.resolve(jsonResponse(candidates))
    }
    if (
      requestUrl(input) === '/api/sessions/session-a/later' &&
      init?.method === 'POST'
    ) {
      return Promise.resolve(jsonResponse({ error: 'Request failed' }, 500))
    }
    return mockSessionActionFetch(input)
  })
  vi.stubGlobal('fetch', fetchMock)
  const currentSession = {
    ...session('session-a', 'Prepare a sample feature'),
    task: {
      id: 'fixture-current-task',
      number: 41,
      title: 'Prepare a sample feature',
      priority: null,
    },
  }
  renderApp()
  publishSessions({ revision: 1, sessions: [currentSession] })

  await act(async () => {
    dispatchKey(window, 'l')
    await flushAsyncState()
  })
  await act(async () => {
    dispatchKey(window, '6')
    await flushAsyncState()
  })
  const taskRow = container.querySelector<HTMLElement>(
    '.wait-palette-row[role="option"]',
  )
  if (taskRow === null)
    throw new Error('The related task candidate was not rendered')
  await act(async () => {
    taskRow.click()
    await flushAsyncState()
  })
  await act(async () => {
    const waitButton =
      container.querySelector<HTMLButtonElement>('.wait-palette-wait')
    if (waitButton === null) throw new Error('Wait action was not rendered')
    waitButton.click()
    await flushAsyncState()
  })

  const snapshot = () => ({
    alert: container.querySelector('[role="alert"]')?.textContent ?? null,
    paletteOpen: container.querySelector('.wait-palette') !== null,
    selectedCandidateTitles: Array.from(
      container.querySelectorAll('.wait-palette-chip-title'),
      (title) => title.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    alert: 'Could not save the wait conditions.',
    paletteOpen: true,
    selectedCandidateTitles: ['Complete a sample dependency'],
  })
})

it('keeps WaitPalette open and disables Wait while saving', async () => {
  const candidates = {
    related: [
      {
        kind: 'task',
        reference: 'fixture-target-task',
        title: 'Complete a sample dependency',
        state: 'in_progress',
        isResolved: false,
      },
    ],
    search: [],
  }
  let resolveWaitPost!: (response: Response) => void
  const waitPost = new Promise<Response>((resolve) => {
    resolveWaitPost = resolve
  })
  const fetchMock = vi.fn<typeof fetch>((input, init) => {
    if (requestUrl(input) === '/api/sessions/session-a/wait-candidates') {
      return Promise.resolve(jsonResponse(candidates))
    }
    if (
      requestUrl(input) === '/api/sessions/session-a/later' &&
      init?.method === 'POST'
    ) {
      return waitPost
    }
    return mockSessionActionFetch(input)
  })
  vi.stubGlobal('fetch', fetchMock)
  const currentSession = {
    ...session('session-a', 'Prepare a sample feature'),
    task: {
      id: 'fixture-current-task',
      number: 41,
      title: 'Prepare a sample feature',
      priority: null,
    },
  }
  renderApp()
  publishSessions({ revision: 1, sessions: [currentSession] })

  await act(async () => {
    dispatchKey(window, 'l')
    await flushAsyncState()
  })
  await act(async () => {
    dispatchKey(window, '6')
    await flushAsyncState()
  })
  const taskRow = container.querySelector<HTMLElement>(
    '.wait-palette-row[role="option"]',
  )
  if (taskRow === null)
    throw new Error('The related task candidate was not rendered')
  await act(async () => {
    taskRow.click()
    await flushAsyncState()
  })
  await act(async () => {
    const waitButton =
      container.querySelector<HTMLButtonElement>('.wait-palette-wait')
    if (waitButton === null) throw new Error('Wait action was not rendered')
    waitButton.click()
    await flushAsyncState()
  })
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Search sessions, tasks, issues, and pull requests"]',
  )
  if (input === null) throw new Error('WaitPalette search was not rendered')
  await act(async () => {
    dispatchKey(input, 'Escape')
    await flushAsyncState()
  })

  const snapshot = () => {
    const waitButton =
      container.querySelector<HTMLButtonElement>('.wait-palette-wait')
    return {
      paletteOpen: container.querySelector('.wait-palette') !== null,
      waitButtonDisabled: waitButton?.disabled ?? null,
      waitButtonLabel: waitButton?.textContent ?? null,
    }
  }
  expect(snapshot()).toEqual({
    paletteOpen: true,
    waitButtonDisabled: true,
    waitButtonLabel: 'Saving…⌘↵',
  })

  await act(async () => {
    resolveWaitPost(new Response(null, { status: 204 }))
    await flushAsyncState()
  })
})

it('selects a WaitPalette candidate with the keyboard', async () => {
  const candidates = {
    related: [
      {
        kind: 'task',
        reference: 'fixture-target-task',
        title: 'Complete a sample dependency',
        state: 'in_progress',
        isResolved: false,
      },
    ],
    search: [],
  }
  const fetchMock = vi.fn<typeof fetch>((input) => {
    if (requestUrl(input) === '/api/sessions/session-a/wait-candidates') {
      return Promise.resolve(jsonResponse(candidates))
    }
    return mockSessionActionFetch(input)
  })
  vi.stubGlobal('fetch', fetchMock)
  const currentSession = {
    ...session('session-a', 'Prepare a sample feature'),
    task: {
      id: 'fixture-current-task',
      number: 41,
      title: 'Prepare a sample feature',
      priority: null,
    },
  }
  renderApp()
  publishSessions({ revision: 1, sessions: [currentSession] })

  await act(async () => {
    dispatchKey(window, 'l')
    await flushAsyncState()
  })
  await act(async () => {
    dispatchKey(window, '6')
    await flushAsyncState()
  })
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Search sessions, tasks, issues, and pull requests"]',
  )
  if (input === null) throw new Error('WaitPalette search was not rendered')
  await act(async () => {
    dispatchKey(input, 'ArrowDown')
    await flushAsyncState()
  })
  const activeRow = container.querySelector<HTMLElement>(
    '.wait-palette-row[data-active="true"]',
  )
  if (activeRow === null)
    throw new Error('Active candidate row was not rendered')
  await act(async () => {
    dispatchKey(input, ' ')
    await flushAsyncState()
  })

  const snapshot = () => ({
    activeCandidateTitles: Array.from(
      container.querySelectorAll<HTMLElement>(
        '.wait-palette-row[data-active="true"]',
      ),
      (row) => row.getAttribute('aria-label'),
    ),
    selectedCandidateTitles: Array.from(
      container.querySelectorAll('.wait-palette-chip-title'),
      (title) => title.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    activeCandidateTitles: ['Complete a sample dependency'],
    selectedCandidateTitles: ['Complete a sample dependency'],
  })
})

it('shows candidate loading and save errors together', async () => {
  const candidates = {
    related: [
      {
        kind: 'task',
        reference: 'fixture-target-task',
        title: 'Complete a sample dependency',
        state: 'in_progress',
        isResolved: false,
      },
    ],
    search: [],
  }
  const fetchMock = vi.fn<typeof fetch>((input, init) => {
    const url = requestUrl(input)
    if (url.startsWith('/api/sessions/session-a/wait-candidates')) {
      const hasQuery = new URL(url, 'http://localhost').searchParams.has('q')
      return Promise.resolve(
        hasQuery
          ? jsonResponse({ error: 'Request failed' }, 500)
          : jsonResponse(candidates),
      )
    }
    if (url === '/api/sessions/session-a/later' && init?.method === 'POST') {
      return Promise.resolve(jsonResponse({ error: 'Request failed' }, 500))
    }
    return mockSessionActionFetch(input)
  })
  vi.stubGlobal('fetch', fetchMock)
  const currentSession = {
    ...session('session-a', 'Prepare a sample feature'),
    task: {
      id: 'fixture-current-task',
      number: 41,
      title: 'Prepare a sample feature',
      priority: null,
    },
  }
  renderApp()
  publishSessions({ revision: 1, sessions: [currentSession] })

  await act(async () => {
    dispatchKey(window, 'l')
    await flushAsyncState()
  })
  await act(async () => {
    dispatchKey(window, '6')
    await flushAsyncState()
  })
  const candidate = Array.from(
    container.querySelectorAll<HTMLElement>('.wait-palette-row[role="option"]'),
  ).find(
    (row) =>
      row
        .getAttribute('aria-label')
        ?.endsWith('Complete a sample dependency') === true,
  )
  if (candidate === undefined) {
    throw new Error('The related task candidate was not rendered')
  }
  await act(async () => {
    candidate.click()
    await flushAsyncState()
  })
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Search sessions, tasks, issues, and pull requests"]',
  )
  if (input === null) throw new Error('WaitPalette search was not rendered')
  const valueSetter = Reflect.getOwnPropertyDescriptor(
    HTMLInputElement.prototype,
    'value',
  )?.set
  if (valueSetter === undefined) throw new Error('Input value setter not found')
  await act(async () => {
    Reflect.apply(valueSetter, input, ['unmatched'])
    input.dispatchEvent(new Event('input', { bubbles: true }))
    await new Promise<void>((resolve) => window.setTimeout(resolve, 200))
    await flushAsyncState()
  })
  await act(async () => {
    const waitButton =
      container.querySelector<HTMLButtonElement>('.wait-palette-wait')
    if (waitButton === null) throw new Error('Wait action was not rendered')
    waitButton.click()
    await flushAsyncState()
  })

  const snapshot = () => ({
    alerts: Array.from(
      container.querySelectorAll('.wait-palette [role="alert"]'),
      (alert) => alert.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    alerts: [
      'Could not load wait candidates.',
      'Could not save the wait conditions.',
    ],
  })
})

it('returns focus to the Later wait action after Escape closes WaitPalette', async () => {
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockImplementation(mockSessionActionFetch)
  vi.stubGlobal('fetch', fetchMock)
  renderApp()
  const currentSession = {
    ...session('session-a', 'First session'),
    task: {
      id: 'fixture-current-task',
      number: 41,
      title: 'First session',
      priority: null,
    },
  }
  publishSessions({
    revision: 1,
    sessions: [currentSession],
  })

  await act(async () => {
    dispatchKey(window, 'l')
    await flushAsyncState()
  })
  const laterWaitAction =
    container.querySelector<HTMLButtonElement>('.later-menu-until')
  if (laterWaitAction === null)
    throw new Error('Later wait action was not rendered')
  await act(async () => {
    laterWaitAction.click()
    await flushAsyncState()
  })
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Search sessions, tasks, issues, and pull requests"]',
  )
  if (input === null) throw new Error('WaitPalette search was not rendered')
  await act(async () => {
    dispatchKey(input, 'Escape')
    await flushAsyncState()
  })

  const currentWaitAction =
    container.querySelector<HTMLButtonElement>('.later-menu-until')
  const snapshot = () => ({
    focusReturnedToLater: document.activeElement === currentWaitAction,
    laterMenuOpen: container.querySelector('.later-menu') !== null,
    waitPaletteOpen: container.querySelector('.wait-palette') !== null,
  })
  expect(snapshot()).toEqual({
    focusReturnedToLater: true,
    laterMenuOpen: true,
    waitPaletteOpen: false,
  })
})

it('ignores modified number shortcuts in the Later menu', async () => {
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockImplementation(mockSessionActionFetch)
  vi.stubGlobal('fetch', fetchMock)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-a', 'First session')],
  })

  await act(async () => {
    dispatchKey(window, 'l')
    await flushAsyncState()
  })
  let modifiedEvent: KeyboardEvent | undefined
  act(() => {
    modifiedEvent = dispatchKey(window, '1', { metaKey: true })
  })

  const snapshot = () => ({
    menuOpen: container.querySelector('.later-menu') !== null,
    modifiedShortcutPrevented: modifiedEvent?.defaultPrevented,
    laterRequests: fetchMock.mock.calls
      .map(([input]) => requestUrl(input))
      .filter((url) => url.endsWith('/later')),
  })
  expect(snapshot()).toEqual({
    menuOpen: true,
    modifiedShortcutPrevented: false,
    laterRequests: [],
  })
})

it('keeps Later open when a preset request is pending and outside is pressed', async () => {
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockImplementation((input) =>
      requestUrl(input) === '/api/sessions/session-a/later'
        ? mockPendingResponse()
        : mockSessionActionFetch(input),
    )
  vi.stubGlobal('fetch', fetchMock)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-a', 'First session')],
  })

  await act(async () => {
    dispatchKey(window, 'l')
    await flushAsyncState()
  })
  act(() => {
    dispatchKey(window, '1')
    dispatchKey(window, '2')
  })
  act(() => {
    document.body.dispatchEvent(
      new PointerEvent('pointerdown', { bubbles: true }),
    )
  })

  const snapshot = () => ({
    menuOpen:
      container.querySelector('[aria-label="Later: First session"]') !== null,
    requests: fetchMock.mock.calls.filter(
      ([input]) => requestUrl(input) === '/api/sessions/session-a/later',
    ),
  })

  expect(snapshot()).toEqual({
    menuOpen: true,
    requests: [
      [
        '/api/sessions/session-a/later',
        {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: '{"preset":"one_hour","expectedDeadline":"2030-03-04T16:00:00Z"}',
        },
      ],
    ],
  })
})

it('disables Back now and preset shortcuts while a Later request is pending', async () => {
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockImplementation((input) =>
      requestUrl(input) === '/api/sessions/session-later/later'
        ? mockPendingResponse()
        : mockSessionActionFetch(input),
    )
  vi.stubGlobal('fetch', fetchMock)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      {
        ...session('session-later', 'Deferred session', 'later'),
        categoryWhenNotLater: 'needs_action',
        laterUntil: '2030-03-11T09:00:00.000Z',
      },
    ],
  })

  act(() => {
    container.querySelector<HTMLButtonElement>('.later-collapsed-row')?.click()
  })
  act(() => {
    container.querySelector<HTMLButtonElement>('[data-session-row]')?.click()
  })
  await act(async () => {
    dispatchKey(window, 'l')
    await flushAsyncState()
  })
  act(() => {
    dispatchKey(window, '1')
  })
  const backNow = container.querySelector<HTMLButtonElement>(
    '[aria-label="Back now: Deferred session"]',
  )
  act(() => {
    backNow?.click()
    dispatchKey(window, '2')
  })

  const snapshot = () => ({
    menuItemsDisabled: Array.from(
      container.querySelectorAll<HTMLButtonElement>('[role="menuitem"]'),
      (button) => button.disabled,
    ),
    requests: fetchMock.mock.calls.filter(
      ([input]) => requestUrl(input) === '/api/sessions/session-later/later',
    ),
  })

  expect(snapshot()).toEqual({
    menuItemsDisabled: [true, true, true, true, true, true, true],
    requests: [
      [
        '/api/sessions/session-later/later',
        {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: '{"preset":"one_hour","expectedDeadline":"2030-03-04T16:00:00Z"}',
        },
      ],
    ],
  })
})

it('accepts a new Later preset after the previous request settles', async () => {
  let resolveFirstRequest: ((response: Response) => void) | undefined
  let shouldHoldFirstRequest = true
  const fetchMock = vi.fn<typeof fetch>().mockImplementation((input) => {
    if (
      requestUrl(input) === '/api/sessions/session-a/later' &&
      shouldHoldFirstRequest
    ) {
      shouldHoldFirstRequest = false
      return new Promise<Response>((resolve) => {
        resolveFirstRequest = resolve
      })
    }
    return mockSessionActionFetch(input)
  })
  vi.stubGlobal('fetch', fetchMock)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-a', 'First session')],
  })
  // A full-width conversation stays open after its session moves to Later.
  clickButton('.repository-nav .nav-row-button:has([title="First session"])')

  await act(async () => {
    dispatchKey(window, 'l')
    await flushAsyncState()
  })
  act(() => {
    dispatchKey(window, '1')
  })
  const resolveSuccess = resolveFirstRequest
  if (resolveSuccess === undefined) {
    throw new Error('The first Later request did not start')
  }
  await act(async () => {
    resolveSuccess(new Response(null, { status: 204 }))
    await flushAsyncState()
  })
  await act(async () => {
    dispatchKey(window, 'l')
    await flushAsyncState()
  })
  await act(async () => {
    dispatchKey(window, '2')
    await flushAsyncState()
  })

  const snapshot = () =>
    fetchMock.mock.calls.filter(
      ([input]) => requestUrl(input) === '/api/sessions/session-a/later',
    )

  expect(snapshot()).toEqual([
    [
      '/api/sessions/session-a/later',
      {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: '{"preset":"one_hour","expectedDeadline":"2030-03-04T16:00:00Z"}',
      },
    ],
    [
      '/api/sessions/session-a/later',
      {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: '{"preset":"this_evening","expectedDeadline":"2030-03-04T19:00:00Z"}',
      },
    ],
  ])
})

it('accepts a new Later preset after a failed request reloads its menu', async () => {
  let resolveFirstRequest: ((response: Response) => void) | undefined
  let resolveReloadRequest: ((response: Response) => void) | undefined
  let laterOptionsRequestCount = 0
  let shouldHoldFirstRequest = true
  const fetchMock = vi.fn<typeof fetch>().mockImplementation((input) => {
    if (requestUrl(input) === '/api/sessions/later-options') {
      laterOptionsRequestCount += 1
      if (laterOptionsRequestCount === 2) {
        return new Promise<Response>((resolve) => {
          resolveReloadRequest = resolve
        })
      }
    }
    if (
      requestUrl(input) === '/api/sessions/session-a/later' &&
      shouldHoldFirstRequest
    ) {
      shouldHoldFirstRequest = false
      return new Promise<Response>((resolve) => {
        resolveFirstRequest = resolve
      })
    }
    return mockSessionActionFetch(input)
  })
  vi.stubGlobal('fetch', fetchMock)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-a', 'First session')],
  })

  await act(async () => {
    dispatchKey(window, 'l')
    await flushAsyncState()
  })
  act(() => {
    dispatchKey(window, '1')
  })
  const resolveFailure = resolveFirstRequest
  if (resolveFailure === undefined) {
    throw new Error('The first Later request did not start')
  }
  await act(async () => {
    resolveFailure(new Response(null, { status: 500 }))
    await flushAsyncState()
  })
  const resolveReload = resolveReloadRequest
  if (resolveReload === undefined) {
    throw new Error('The Later return times were not reloaded')
  }
  await act(async () => {
    resolveReload(
      new Response(JSON.stringify(laterPresetTimes), { status: 200 }),
    )
    await flushAsyncState()
  })
  const menuSnapshot = () => ({
    isOpen:
      container.querySelector('[aria-label="Later: First session"]') !== null,
    disabledItems: Array.from(
      container.querySelectorAll<HTMLButtonElement>('[role="menuitem"]'),
      (item) => item.disabled,
    ),
  })
  expect(menuSnapshot()).toEqual({
    isOpen: true,
    disabledItems: [false, false, false, false, false, false],
  })
  await act(async () => {
    dispatchKey(window, '2')
    await flushAsyncState()
  })

  const snapshot = () =>
    fetchMock.mock.calls.filter(
      ([input]) => requestUrl(input) === '/api/sessions/session-a/later',
    )

  expect(snapshot()).toEqual([
    [
      '/api/sessions/session-a/later',
      {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: '{"preset":"one_hour","expectedDeadline":"2030-03-04T16:00:00Z"}',
      },
    ],
    [
      '/api/sessions/session-a/later',
      {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: '{"preset":"this_evening","expectedDeadline":"2030-03-04T19:00:00Z"}',
      },
    ],
  ])
})

it('returns a Later session immediately from the menu', async () => {
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockImplementation(mockSessionActionFetch)
  vi.stubGlobal('fetch', fetchMock)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      {
        ...session('session-later', 'Deferred session', 'later'),
        categoryWhenNotLater: 'needs_action',
        laterUntil: '2030-03-11T09:00:00.000Z',
      },
    ],
  })

  act(() => {
    container.querySelector<HTMLButtonElement>('.later-collapsed-row')?.click()
  })
  act(() => {
    container.querySelector<HTMLButtonElement>('[data-session-row]')?.click()
  })
  await act(async () => {
    dispatchKey(window, 'l')
    await vi.waitFor(() => {
      expect(
        container.querySelector('[aria-label="Back now: Deferred session"]')
          ?.textContent,
      ).toEqual('Back now')
    })
  })
  await act(async () => {
    container
      .querySelector<HTMLButtonElement>(
        '[aria-label="Back now: Deferred session"]',
      )
      ?.click()
    await flushAsyncState()
  })

  expect(
    fetchMock.mock.calls.filter(([input]) =>
      [
        '/api/sessions/later-options',
        '/api/sessions/session-later/later',
      ].includes(requestUrl(input)),
    ),
  ).toEqual([
    ['/api/sessions/later-options'],
    [
      '/api/sessions/session-later/later',
      {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: '{"preset":"back_now"}',
      },
    ],
  ])
})

it.each([
  {
    scenario: 'a failed request',
    response: new Response(null, { status: 503 }),
  },
  {
    scenario: 'an invalid response',
    response: new Response('{', { status: 200 }),
  },
])('disables Later presets after $scenario', async ({ response }) => {
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockImplementation((input) =>
      isConversationPaneRequest(input)
        ? mockPendingResponse()
        : Promise.resolve(response),
    )
  vi.stubGlobal('fetch', fetchMock)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-a', 'First session')],
  })

  await act(async () => {
    dispatchKey(window, 'l')
    await flushAsyncState()
  })

  const snapshot = () => ({
    message: container.querySelector('.later-menu-error')?.textContent,
    disabled: Array.from(
      container.querySelectorAll<HTMLButtonElement>('[role="menuitem"]'),
      (button) => button.disabled,
    ),
  })

  expect(snapshot()).toEqual({
    message: 'Could not load return times.',
    disabled: [true, true, true, true, true, false],
  })
})

it('ignores return times from an earlier Later menu request', async () => {
  let resolveFirst!: (response: Response) => void
  let resolveSecond!: (response: Response) => void
  const firstResponse = new Promise<Response>((resolve) => {
    resolveFirst = resolve
  })
  const secondResponse = new Promise<Response>((resolve) => {
    resolveSecond = resolve
  })
  const optionResponses = [firstResponse, secondResponse]
  const fetchMock = vi.fn<typeof fetch>().mockImplementation((input) => {
    if (isConversationPaneRequest(input)) {
      return mockPendingResponse()
    }
    if (requestUrl(input) === '/api/sessions/later-options') {
      return (
        optionResponses.shift() ??
        Promise.resolve(new Response(null, { status: 500 }))
      )
    }
    return Promise.resolve(new Response(null, { status: 204 }))
  })
  vi.stubGlobal('fetch', fetchMock)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-a', 'First session'),
      session('session-b', 'Second session'),
    ],
  })

  act(() => {
    dispatchKey(window, 'l')
  })
  act(() => {
    dispatchKey(window, 'Escape')
  })
  act(() => {
    dispatchKey(window, 'j')
  })
  act(() => {
    dispatchKey(window, 'l')
  })
  await act(async () => {
    resolveSecond(
      new Response(
        JSON.stringify({
          ...laterPresetTimes,
          one_hour: { when: '22:00', deadline: '2030-03-04T22:00:00Z' },
        }),
        { status: 200 },
      ),
    )
    await flushAsyncState()
  })
  await act(async () => {
    resolveFirst(
      new Response(
        JSON.stringify({
          ...laterPresetTimes,
          one_hour: { when: '14:00', deadline: '2030-03-04T14:00:00Z' },
        }),
        { status: 200 },
      ),
    )
    await flushAsyncState()
  })

  const returnTime = container.querySelector('.later-menu-when')?.textContent
  expect(returnTime).toEqual('22:00')
})

it('adds a session to Starred from the selected session header', async () => {
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockImplementation((input) =>
      isConversationPaneRequest(input)
        ? mockPendingResponse()
        : Promise.resolve(new Response(null, { status: 204 })),
    )
  vi.stubGlobal('fetch', fetchMock)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-a', 'First session')],
  })
  clickButton('.repository-nav .nav-row-button:has([title="First session"])')

  const todayButton = container.querySelector<HTMLButtonElement>(
    '.conversation-today-toggle[aria-label="Add to Starred"]',
  )
  await act(async () => {
    todayButton?.click()
    await flushAsyncState()
  })

  const snapshot = () =>
    fetchMock.mock.calls.filter(([input]) =>
      requestUrl(input).endsWith('/today'),
    )
  expect(snapshot()).toEqual([
    [
      '/api/sessions/session-a/today',
      {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: '{"isToday":true}',
      },
    ],
  ])
})

it('keeps the Starred action in the selected session header', () => {
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [{ ...session('session-a', 'First session'), isToday: true }],
  })
  clickButton('.repository-nav .nav-row-button:has([title="First session"])')

  expect(
    container
      .querySelector<HTMLButtonElement>(
        '.conversation-today-toggle[aria-pressed="true"]',
      )
      ?.getAttribute('aria-label'),
  ).toEqual('Remove from Starred')
})

it('reports a Starred update failure', async () => {
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockImplementation((input) =>
      isConversationPaneRequest(input)
        ? mockPendingResponse()
        : Promise.resolve(new Response(null, { status: 500 })),
    )
  vi.stubGlobal('fetch', fetchMock)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-a', 'First session')],
  })
  clickButton('.repository-nav .nav-row-button:has([title="First session"])')

  const starredButton = container.querySelector<HTMLButtonElement>(
    '.conversation-today-toggle[aria-label="Add to Starred"]',
  )
  await act(async () => {
    starredButton?.click()
    await flushAsyncState()
  })

  expect(
    container.querySelector('.load-message.is-error')?.textContent,
  ).toEqual('Could not update Starred.')
})

it('skips collapsed Later sessions during keyboard navigation', () => {
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-a', 'Needs action session'),
      session('session-later', 'Later session', 'later'),
      session('session-done', 'Done session', 'done'),
    ],
  })
  clickButton('.done-toggle')

  let event: KeyboardEvent | null = null
  act(() => {
    event = dispatchKey(window, 'j')
  })

  const snapshot = () => ({
    selectedTitle: readSelectedTitle(),
    defaultPrevented: event?.defaultPrevented,
    laterRowsVisible: container.querySelector('.later-session-list') !== null,
  })

  expect(snapshot()).toEqual({
    selectedTitle: 'Done session',
    defaultPrevented: true,
    laterRowsVisible: false,
  })
})

it('keeps j and k on visible sessions when a wait group is folded', () => {
  const target = {
    id: 'https://example.test/fixture-org/repo/pull/24',
    kind: 'github_pull_request',
    reference: 'https://example.test/fixture-org/repo/pull/24',
    title: 'Update the retry policy',
    url: 'https://example.test/fixture-org/repo/pull/24',
    state: 'waiting',
  } as const
  const waitingSession = (id: string, title: string): Session => ({
    ...session(id, title, 'later'),
    untilDone: { waiting: true, targets: [target] },
  })
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-needs-action', 'Needs action session'),
      session('session-timed-later', 'Timed Later session', 'later'),
      waitingSession('session-group-first', 'First grouped session'),
      waitingSession('session-group-second', 'Second grouped session'),
      session('session-done', 'Done session', 'done'),
    ],
  })
  clickButton('.done-toggle')
  clickButton('.later-collapsed-row')
  clickButton('[data-session-row].category-needs_action')
  const needsAction = readSelectedTitle()

  const selectedTitles = () => {
    act(() => {
      dispatchKey(window, 'j')
    })
    const first = readSelectedTitle()
    act(() => {
      dispatchKey(window, 'j')
    })
    const second = readSelectedTitle()
    act(() => {
      dispatchKey(window, 'j')
    })
    const timed = readSelectedTitle()
    return [first, second, timed]
  }
  const beforeFold = selectedTitles()
  act(() => {
    dispatchKey(window, 'k')
  })
  const selectedBeforeFold = readSelectedTitle()
  clickButton('.later-group-toggle')
  const selectedAfterFold = readSelectedTitle()
  act(() => {
    dispatchKey(window, 'k')
  })
  const afterFoldBackward = readSelectedTitle()
  act(() => {
    dispatchKey(window, 'j')
  })
  const afterFoldForward = readSelectedTitle()
  const afterFoldSequence = [afterFoldForward]
  act(() => {
    dispatchKey(window, 'j')
  })
  afterFoldSequence.push(readSelectedTitle())

  const snapshot = () => ({
    needsAction,
    beforeFold,
    selectedBeforeFold,
    selectedAfterFold,
    afterFoldBackward,
    afterFoldSequence,
    visibleTitles: Array.from(
      container.querySelectorAll(
        '.later-group .session-title, .later-session-list .session-title',
      ),
      (title) => title.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    needsAction: 'Needs action session',
    beforeFold: [
      'First grouped session',
      'Second grouped session',
      'Timed Later session',
    ],
    selectedBeforeFold: 'Second grouped session',
    selectedAfterFold: null,
    afterFoldBackward: 'Needs action session',
    afterFoldSequence: ['Timed Later session', 'Done session'],
    visibleTitles: ['Timed Later session'],
  })
})

it('navigates a multi-target session once while any of its groups is open', () => {
  const pullRequest = {
    id: 'https://example.test/fixture-org/repo/pull/25',
    kind: 'github_pull_request',
    reference: 'https://example.test/fixture-org/repo/pull/25',
    title: 'Update the retry policy',
    url: 'https://example.test/fixture-org/repo/pull/25',
    state: 'waiting',
  } as const
  const issue = {
    id: 'https://example.test/fixture-org/repo/issues/26',
    kind: 'github_issue',
    reference: 'https://example.test/fixture-org/repo/issues/26',
    title: 'Document delivery behavior',
    url: 'https://example.test/fixture-org/repo/issues/26',
    state: 'waiting',
  } as const
  const waitingSession = (
    id: string,
    title: string,
    targets: UntilDoneTarget[],
  ): Session => ({
    ...session(id, title, 'later'),
    untilDone: { waiting: true, targets },
  })

  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-needs-action', 'Needs action session'),
      waitingSession('session-pull-request-only', 'Pull request session', [
        pullRequest,
      ]),
      waitingSession('session-two-targets', 'Multi-target session', [
        pullRequest,
        issue,
      ]),
      session('session-timed-later', 'Timed Later session', 'later'),
    ],
  })
  clickButton('.later-collapsed-row')
  clickButton('.later-group-toggle')
  clickButton('[data-session-row].category-needs_action')

  act(() => {
    dispatchKey(window, 'j')
  })
  const first = readSelectedTitle()
  act(() => {
    dispatchKey(window, 'j')
  })
  const second = readSelectedTitle()

  const snapshot = () => ({
    first,
    second,
    groups: Array.from(container.querySelectorAll('.later-group'), (group) => ({
      label: group.getAttribute('aria-label'),
      open: group.getAttribute('data-open'),
      sessions: Array.from(
        group.querySelectorAll('.session-title'),
        (title) => title.textContent,
      ),
    })),
  })

  expect(snapshot()).toEqual({
    first: 'Multi-target session',
    second: 'Timed Later session',
    groups: [
      {
        label: 'Waiting for PR #25',
        open: 'false',
        sessions: [],
      },
      {
        label: 'Waiting for issue #26',
        open: 'true',
        sessions: ['Multi-target session'],
      },
    ],
  })
})

it('skips a mixed-state wait when its only waiting group is folded', () => {
  const targets: UntilDoneTarget[] = [
    {
      id: 'https://example.test/fixture-org/repo/pull/27',
      kind: 'github_pull_request',
      reference: 'https://example.test/fixture-org/repo/pull/27',
      title: 'Update the fictional retry policy',
      url: 'https://example.test/fixture-org/repo/pull/27',
      state: 'resolved',
    },
    {
      id: 'https://example.test/fixture-org/repo/issues/28',
      kind: 'github_issue',
      reference: 'https://example.test/fixture-org/repo/issues/28',
      title: 'Document the fictional behavior',
      url: 'https://example.test/fixture-org/repo/issues/28',
      state: 'waiting',
    },
  ]
  const mixedWaitSession: Session = {
    ...session('session-mixed-wait', 'Mixed-state wait session', 'later'),
    untilDone: { waiting: true, targets },
  }

  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-needs-action', 'Needs action session'),
      mixedWaitSession,
      session('session-done', 'Done session', 'done'),
    ],
  })
  clickButton('.done-toggle')
  clickButton('.later-collapsed-row')
  clickButton('.later-group-toggle')
  clickButton('[data-session-row].category-needs_action')

  act(() => {
    dispatchKey(window, 'j')
  })

  const snapshot = () => ({
    selectedTitle: readSelectedTitle(),
    group: Array.from(container.querySelectorAll('.later-group'), (group) => ({
      label: group.getAttribute('aria-label'),
      open: group.getAttribute('data-open'),
      sessionTitles: Array.from(
        group.querySelectorAll('.session-title'),
        (title) => title.textContent,
      ),
    })),
  })

  expect(snapshot()).toEqual({
    selectedTitle: 'Done session',
    group: [
      {
        label: 'Waiting for issue #28',
        open: 'false',
        sessionTitles: [],
      },
    ],
  })
})

it('navigates duplicate Later rows by group and keeps the selected occurrence', () => {
  const pullRequest: UntilDoneTarget = {
    id: 'https://example.test/fixture-org/repo/pull/31',
    kind: 'github_pull_request',
    reference: 'https://example.test/fixture-org/repo/pull/31',
    title: 'Update the fictional retry policy',
    url: 'https://example.test/fixture-org/repo/pull/31',
    state: 'waiting',
  }
  const issue: UntilDoneTarget = {
    id: 'https://example.test/fixture-org/repo/issues/32',
    kind: 'github_issue',
    reference: 'https://example.test/fixture-org/repo/issues/32',
    title: 'Document the fictional retry policy',
    url: 'https://example.test/fixture-org/repo/issues/32',
    state: 'waiting',
  }
  const waitingSession = (
    id: string,
    title: string,
    targets: UntilDoneTarget[],
  ): Session => ({
    ...session(id, title, 'later'),
    untilDone: { waiting: true, targets },
  })

  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-needs-action', 'Needs action session'),
      waitingSession('session-multi-target', 'Multi-target session', [
        pullRequest,
        issue,
      ]),
      waitingSession('session-pull-request', 'Pull request session', [
        pullRequest,
      ]),
      waitingSession('session-issue', 'Issue session', [issue]),
    ],
  })
  clickButton('.later-collapsed-row')
  clickButton('[data-session-row].category-needs_action')

  const selectedOccurrence = () => {
    const selectedRow = container.querySelector<HTMLButtonElement>(
      '[data-session-row][aria-current="true"]',
    )
    return {
      title: selectedRow?.querySelector('.session-title')?.textContent ?? null,
      group:
        selectedRow?.closest('.later-group')?.getAttribute('aria-label') ??
        null,
      selectedRowCount: container.querySelectorAll(
        '[data-session-row][aria-current="true"]',
      ).length,
    }
  }
  const sequence: ReturnType<typeof selectedOccurrence>[] = []
  for (let index = 0; index < 4; index += 1) {
    act(() => {
      dispatchKey(window, 'j')
    })
    sequence.push(selectedOccurrence())
  }

  const issueGroup = container.querySelector<HTMLElement>(
    '.later-group[aria-label="Waiting for issue #32"]',
  )
  const multiTargetRow = Array.from(
    issueGroup?.querySelectorAll<HTMLButtonElement>('[data-session-row]') ?? [],
  ).find(
    (row) =>
      row.querySelector('.session-title')?.textContent ===
      'Multi-target session',
  )
  if (multiTargetRow === undefined) {
    throw new Error('The duplicate session row in the issue group is missing')
  }
  act(() => {
    multiTargetRow.click()
  })
  const clickedOccurrence = selectedOccurrence()
  act(() => {
    dispatchKey(window, 'j')
  })
  const afterClickedRow = selectedOccurrence()
  act(() => {
    dispatchKey(window, 'k')
  })
  const afterBackward = selectedOccurrence()

  const snapshot = () => ({
    sequence,
    clickedOccurrence,
    afterClickedRow,
    afterBackward,
  })
  expect(snapshot()).toEqual({
    sequence: [
      {
        title: 'Multi-target session',
        group: 'Waiting for PR #31',
        selectedRowCount: 1,
      },
      {
        title: 'Pull request session',
        group: 'Waiting for PR #31',
        selectedRowCount: 1,
      },
      {
        title: 'Multi-target session',
        group: 'Waiting for issue #32',
        selectedRowCount: 1,
      },
      {
        title: 'Issue session',
        group: 'Waiting for issue #32',
        selectedRowCount: 1,
      },
    ],
    clickedOccurrence: {
      title: 'Multi-target session',
      group: 'Waiting for issue #32',
      selectedRowCount: 1,
    },
    afterClickedRow: {
      title: 'Issue session',
      group: 'Waiting for issue #32',
      selectedRowCount: 1,
    },
    afterBackward: {
      title: 'Multi-target session',
      group: 'Waiting for issue #32',
      selectedRowCount: 1,
    },
  })
})

it('scrolls the chosen Later occurrence when duplicate rows have the same session id', () => {
  const pullRequest: UntilDoneTarget = {
    id: 'https://example.test/fixture-org/repo/pull/34',
    kind: 'github_pull_request',
    reference: 'https://example.test/fixture-org/repo/pull/34',
    title: 'Update the fictional retry policy',
    url: 'https://example.test/fixture-org/repo/pull/34',
    state: 'waiting',
  }
  const issue: UntilDoneTarget = {
    id: 'https://example.test/fixture-org/repo/issues/35',
    kind: 'github_issue',
    reference: 'https://example.test/fixture-org/repo/issues/35',
    title: 'Document the fictional retry policy',
    url: 'https://example.test/fixture-org/repo/issues/35',
    state: 'waiting',
  }
  const scrollIntoView = vi.spyOn(HTMLElement.prototype, 'scrollIntoView')
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      {
        ...session('session-duplicate-row', 'Duplicate row session', 'later'),
        untilDone: { waiting: true, targets: [pullRequest, issue] },
      },
    ],
  })
  clickButton('.later-collapsed-row')
  const pullRequestRow = container.querySelector<HTMLButtonElement>(
    '.later-group[aria-label="Waiting for PR #34"] [data-session-row]',
  )
  if (pullRequestRow === null) {
    throw new Error('The pull request group row is missing')
  }
  act(() => {
    pullRequestRow.click()
  })
  scrollIntoView.mockClear()
  act(() => {
    dispatchKey(window, 'j')
  })

  const snapshot = () => ({
    selectedGroup:
      container
        .querySelector('[data-session-row][aria-current="true"]')
        ?.closest('.later-group')
        ?.getAttribute('aria-label') ?? null,
    scrollTargets: scrollIntoView.mock.contexts.map((target) =>
      target instanceof HTMLElement
        ? (target.closest('.later-group')?.getAttribute('aria-label') ?? null)
        : null,
    ),
  })
  expect(snapshot()).toEqual({
    selectedGroup: 'Waiting for issue #35',
    scrollTargets: ['Waiting for issue #35'],
  })
})

it('keeps a folded duplicate row as the keyboard anchor', () => {
  const targetA: UntilDoneTarget = {
    id: 'https://example.test/fixture-org/repo/pull/41',
    kind: 'github_pull_request',
    reference: 'https://example.test/fixture-org/repo/pull/41',
    title: 'Update the fictional retry policy',
    url: 'https://example.test/fixture-org/repo/pull/41',
    state: 'waiting',
  }
  const targetB: UntilDoneTarget = {
    id: 'https://example.test/fixture-org/repo/pull/42',
    kind: 'github_pull_request',
    reference: 'https://example.test/fixture-org/repo/pull/42',
    title: 'Document the fictional retry policy',
    url: 'https://example.test/fixture-org/repo/pull/42',
    state: 'waiting',
  }
  const targetC: UntilDoneTarget = {
    id: 'https://example.test/fixture-org/repo/pull/43',
    kind: 'github_pull_request',
    reference: 'https://example.test/fixture-org/repo/pull/43',
    title: 'Review the fictional retry policy',
    url: 'https://example.test/fixture-org/repo/pull/43',
    state: 'waiting',
  }
  const targetD: UntilDoneTarget = {
    id: 'https://example.test/fixture-org/repo/pull/44',
    kind: 'github_pull_request',
    reference: 'https://example.test/fixture-org/repo/pull/44',
    title: 'Publish the fictional retry policy',
    url: 'https://example.test/fixture-org/repo/pull/44',
    state: 'waiting',
  }
  const waitingSession = (
    id: string,
    title: string,
    waitTargets: UntilDoneTarget[],
  ): Session => ({
    ...session(id, title, 'later'),
    untilDone: { waiting: true, targets: waitTargets },
  })

  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      waitingSession('session-group-a', 'Group A session', [targetA]),
      waitingSession('session-group-c', 'Group C session', [targetC]),
      waitingSession('session-duplicate-anchor', 'Duplicate anchor session', [
        targetA,
        targetB,
      ]),
      waitingSession('session-group-d', 'Group D session', [targetD]),
    ],
  })
  clickButton('.later-collapsed-row')
  clickButton(
    '.later-group[aria-label="Waiting for PR #42"] [data-session-row]',
  )
  clickButton(
    '.later-group[aria-label="Waiting for PR #41"] .later-group-toggle',
  )
  clickButton(
    '.later-group[aria-label="Waiting for PR #42"] .later-group-toggle',
  )

  act(() => {
    dispatchKey(window, 'j')
  })

  const snapshot = () => {
    const selectedRow = container.querySelector<HTMLButtonElement>(
      '[data-session-row][aria-current="true"]',
    )
    return {
      title: selectedRow?.querySelector('.session-title')?.textContent ?? null,
      group:
        selectedRow?.closest('.later-group')?.getAttribute('aria-label') ??
        null,
      selectedRowCount: container.querySelectorAll(
        '[data-session-row][aria-current="true"]',
      ).length,
    }
  }
  expect(snapshot()).toEqual({
    title: 'Group D session',
    group: 'Waiting for PR #44',
    selectedRowCount: 1,
  })
})

it('clears a folded Later group after its last session resumes', () => {
  const target: UntilDoneTarget = {
    id: 'https://example.test/fixture-org/repo/pull/33',
    kind: 'github_pull_request',
    reference: 'https://example.test/fixture-org/repo/pull/33',
    title: 'Update the fictional retry policy',
    url: 'https://example.test/fixture-org/repo/pull/33',
    state: 'waiting',
  }
  const waitingSession: Session = {
    ...session('session-waiting-for-target', 'Waiting for target', 'later'),
    untilDone: { waiting: true, targets: [target] },
  }

  renderApp()
  publishSessions({ revision: 1, sessions: [waitingSession] })
  clickButton('.later-collapsed-row')
  clickButton('.later-group-toggle')
  publishSessions({
    revision: 2,
    sessions: [
      {
        ...session(
          'session-waiting-for-target',
          'Resumed session',
          'in_progress',
        ),
        untilDone: { waiting: false, targets: [] },
      },
    ],
  })
  publishSessions({
    revision: 3,
    sessions: [
      {
        ...session('session-new-waiter', 'New waiter', 'later'),
        untilDone: { waiting: true, targets: [target] },
      },
    ],
  })

  const snapshot = () =>
    Array.from(container.querySelectorAll('.later-group'), (group) => ({
      label: group.getAttribute('aria-label'),
      open: group.getAttribute('data-open'),
      sessions: Array.from(
        group.querySelectorAll('.session-title'),
        (title) => title.textContent,
      ),
    }))
  expect(snapshot()).toEqual([
    {
      label: 'Waiting for PR #33',
      open: 'true',
      sessions: ['New waiter'],
    },
  ])
})

it('closes Later when its target session disappears', async () => {
  const fetchMock = vi
    .fn<typeof fetch>()
    .mockImplementation(mockSessionActionFetch)
  vi.stubGlobal('fetch', fetchMock)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-a', 'Later target'),
      session('session-b', 'Remaining session'),
    ],
  })

  await act(async () => {
    dispatchKey(window, 'l')
    await new Promise((resolve) => window.setTimeout(resolve, 0))
  })
  publishSessions({
    revision: 2,
    sessions: [session('session-b', 'Remaining session')],
  })

  let numberKeyEvent: KeyboardEvent | null = null
  act(() => {
    numberKeyEvent = dispatchKey(window, '3')
  })

  const snapshot = () => ({
    menu: container.querySelector('[role="menu"]'),
    selectedTitle: readSelectedTitle(),
    numberKeyPrevented: numberKeyEvent?.defaultPrevented,
    requests: fetchMock.mock.calls.filter(
      ([input]) => requestUrl(input) === '/api/sessions/later-options',
    ),
  })

  expect(snapshot()).toEqual({
    menu: null,
    selectedTitle: 'Remaining session',
    numberKeyPrevented: false,
    requests: [['/api/sessions/later-options']],
  })
})

it('returns a Later session after its deadline without a feed update', async () => {
  vi.useFakeTimers()
  vi.setSystemTime(new Date('2026-11-10T00:00:00.000Z'))
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      {
        ...session('session-later', 'Deferred session', 'later'),
        categoryWhenNotLater: 'needs_action',
        laterUntil: new Date(Date.now() + 1_000).toISOString(),
        waitingItems: [{ kind: 'Question', since: '2026-11-09T00:00:00.000Z' }],
      },
    ],
  })
  const before = {
    needsActionTitles: Array.from(
      container.querySelectorAll<HTMLElement>(
        '.inbox-item-group .inbox-item-title',
      ),
      (element) => element.textContent,
    ),
    laterCount: container.querySelector('.later-section-count')?.textContent,
  }

  await act(async () => {
    await vi.advanceTimersByTimeAsync(1_000)
  })

  const after = {
    needsActionTitles: Array.from(
      container.querySelectorAll<HTMLElement>(
        '.inbox-item-group .inbox-item-title',
      ),
      (element) => element.textContent,
    ),
    laterCount: container.querySelector('.later-section-count')?.textContent,
  }

  const snapshot = () => ({ before, after })

  expect(snapshot()).toEqual({
    before: { needsActionTitles: [], laterCount: '1' },
    after: { needsActionTitles: ['Deferred session'], laterCount: '0' },
  })
})

it('focuses the reply field after selecting a session in Inbox', async () => {
  mockComposerActions(true)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('fixture-inbox-session', 'Inbox session')],
  })
  act(() => {
    container.querySelector<HTMLButtonElement>('[data-session-row]')?.click()
  })
  await waitForComposerActions()

  const textarea = container.querySelector<HTMLTextAreaElement>(
    '.conversation-composer textarea',
  )
  const snapshot = () => ({
    composerExists: textarea !== null,
    focused: document.activeElement === textarea,
  })
  expect(snapshot()).toEqual({ composerExists: true, focused: true })
})

it('does not move reply focus when navigating with j and k', async () => {
  mockComposerActions(true)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('fixture-first-session', 'First session'),
      session('fixture-second-session', 'Second session'),
    ],
  })
  act(() => {
    container.querySelector<HTMLButtonElement>('[data-session-row]')?.click()
  })
  await waitForComposerActions()
  const outsideButton = document.createElement('button')
  document.body.append(outsideButton)
  outsideButton.focus()
  act(() => {
    dispatchKey(window, 'j')
  })

  const textarea = container.querySelector<HTMLTextAreaElement>(
    '.conversation-composer textarea',
  )
  const snapshot = () => ({
    selectedTitle: readSelectedTitle(),
    outsideButtonRetainsFocus: document.activeElement === outsideButton,
    composerFocused: document.activeElement === textarea,
  })
  expect(snapshot()).toEqual({
    selectedTitle: 'Second session',
    outsideButtonRetainsFocus: true,
    composerFocused: false,
  })
  outsideButton.remove()
})

it('does not focus the reply field on a mobile session selection', async () => {
  mockComposerActions(true)
  mobileViewportMatches = true
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('fixture-mobile-session', 'Mobile session')],
  })
  openConversationFromItem()
  await waitForComposerActions()

  const textarea = container.querySelector<HTMLTextAreaElement>(
    '.conversation-composer textarea',
  )
  const snapshot = () => ({
    composerExists: textarea !== null,
    focused: document.activeElement === textarea,
    actionsSettled: container
      .querySelector<HTMLFormElement>('.conversation-composer')
      ?.getAttribute('data-actions-settled'),
  })
  expect(snapshot()).toEqual({
    composerExists: true,
    focused: false,
    actionsSettled: 'true',
  })
})

it('ignores the i shortcut on mobile', async () => {
  mockComposerActions(true)
  mobileViewportMatches = true
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('fixture-mobile-shortcut-session', 'Mobile session')],
  })
  openConversationFromItem()
  await waitForComposerActions()

  const textarea = container.querySelector<HTMLTextAreaElement>(
    '.conversation-composer textarea',
  )
  const outsideButton = document.createElement('button')
  document.body.append(outsideButton)
  outsideButton.focus()
  const events: KeyboardEvent[] = []
  act(() => {
    events.push(dispatchKey(outsideButton, 'i'))
  })
  const snapshot = () => ({
    focused: document.activeElement === textarea,
    buttonRetainsFocus: document.activeElement === outsideButton,
    defaultPrevented: events[0]?.defaultPrevented,
  })
  expect(snapshot()).toEqual({
    focused: false,
    buttonRetainsFocus: true,
    defaultPrevented: false,
  })
  outsideButton.remove()
})

it('uses i to focus an enabled reply field without inserting the key', async () => {
  mockComposerActions(true)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('fixture-shortcut-session', 'Shortcut session')],
  })
  act(() => {
    container.querySelector<HTMLButtonElement>('[data-session-row]')?.click()
  })
  await waitForComposerActions()
  const textarea = container.querySelector<HTMLTextAreaElement>(
    '.conversation-composer textarea',
  )
  const outsideButton = document.createElement('button')
  document.body.append(outsideButton)
  outsideButton.focus()
  const events: KeyboardEvent[] = []
  act(() => {
    events.push(dispatchKey(outsideButton, 'i', { shiftKey: true }))
    events.push(dispatchKey(outsideButton, 'i', { ctrlKey: true }))
    events.push(dispatchKey(outsideButton, 'i', { metaKey: true }))
    events.push(dispatchKey(outsideButton, 'i', { altKey: true }))
    events.push(dispatchKey(outsideButton, 'i'))
  })

  const snapshot = () => ({
    focused: document.activeElement === textarea,
    defaultPrevented: events.map((event) => event.defaultPrevented),
    draft: textarea?.value,
  })
  expect(snapshot()).toEqual({
    focused: true,
    defaultPrevented: [false, false, false, false, true],
    draft: '',
  })
  outsideButton.remove()
})

it('keeps reply focus available when action metadata cannot be loaded', async () => {
  mockComposerActionsFailure()
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('fixture-action-error-session', 'Action error session')],
  })
  act(() => {
    container.querySelector<HTMLButtonElement>('[data-session-row]')?.click()
  })
  await waitForComposerActions()

  const textarea = container.querySelector<HTMLTextAreaElement>(
    '.conversation-composer textarea',
  )
  const focusedOnOpen = document.activeElement === textarea
  const outsideButton = document.createElement('button')
  document.body.append(outsideButton)
  outsideButton.focus()
  const events: KeyboardEvent[] = []
  act(() => {
    events.push(dispatchKey(outsideButton, 'i'))
  })
  const snapshot = () => ({
    focusedOnOpen,
    refocusedWithShortcut: document.activeElement === textarea,
    shortcutPrevented: events[0]?.defaultPrevented,
    draft: textarea?.value,
  })
  expect(snapshot()).toEqual({
    focusedOnOpen: true,
    refocusedWithShortcut: true,
    shortcutPrevented: true,
    draft: '',
  })
  outsideButton.remove()
})

it('does nothing when a selected session cannot accept replies', async () => {
  mockComposerActions(false)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('fixture-disabled-session', 'Disabled session')],
  })
  act(() => {
    container.querySelector<HTMLButtonElement>('[data-session-row]')?.click()
  })
  await act(async () => {
    for (
      let index = 0;
      index < 12 && container.querySelector('.conversation-ended') === null;
      index += 1
    ) {
      await Promise.resolve()
    }
  })
  const textarea = container.querySelector<HTMLTextAreaElement>(
    '.conversation-composer textarea',
  )
  const outsideButton = document.createElement('button')
  document.body.append(outsideButton)
  outsideButton.focus()
  const events: KeyboardEvent[] = []
  act(() => {
    events.push(dispatchKey(outsideButton, 'i'))
  })

  const snapshot = () => ({
    selectedTitle: readSelectedTitle(),
    endedBannerVisible: container.querySelector('.conversation-ended') !== null,
    composerExists: textarea !== null,
    buttonRetainsFocus: document.activeElement === outsideButton,
    defaultPrevented: events[0]?.defaultPrevented,
  })
  expect(snapshot()).toEqual({
    selectedTitle: 'Disabled session',
    endedBannerVisible: true,
    composerExists: false,
    buttonRetainsFocus: true,
    defaultPrevented: false,
  })
  outsideButton.remove()
})

it('ignores shortcuts from input fields and events with modifiers', () => {
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-a', 'First session')],
  })

  const input = document.createElement('input')
  const textarea = document.createElement('textarea')
  textarea.value = 'Keep this draft'
  const select = document.createElement('select')
  const editable = document.createElement('div')
  editable.contentEditable = 'true'
  document.body.append(input, textarea, select, editable)

  const events: KeyboardEvent[] = []
  act(() => {
    events.push(dispatchKey(input, 'j'))
    events.push(dispatchKey(textarea, 'j'))
    events.push(dispatchKey(select, 'j'))
    events.push(dispatchKey(editable, 'j'))
    events.push(dispatchKey(input, 'i'))
    events.push(dispatchKey(textarea, 'i'))
    events.push(dispatchKey(select, 'i'))
    events.push(dispatchKey(editable, 'i'))
    events.push(dispatchKey(input, '.', { metaKey: true }))
    events.push(dispatchKey(window, 'j', { altKey: true }))
    events.push(dispatchKey(window, 'j', { ctrlKey: true }))
    events.push(dispatchKey(window, 'j', { metaKey: true }))
    events.push(dispatchKey(window, 'j', { shiftKey: true }))
  })

  const snapshot = () => ({
    selectedTitle: readSelectedTitle(),
    textareaValue: textarea.value,
    defaultPrevented: events.map((event) => event.defaultPrevented),
  })

  expect(snapshot()).toEqual({
    selectedTitle: 'First session',
    textareaValue: 'Keep this draft',
    defaultPrevented: [
      false,
      false,
      false,
      false,
      false,
      false,
      false,
      false,
      false,
      false,
      false,
      false,
      false,
    ],
  })
  input.remove()
  textarea.remove()
  select.remove()
  editable.remove()
})

it('selects the first remaining row when an update removes the selected one', () => {
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-a', 'First session'),
      session('session-b', 'Selected session'),
      session('session-later', 'Future category', 'later'),
    ],
  })

  act(() => {
    dispatchKey(window, 'j')
  })
  const selectedBeforeUpdate = readSelectedTitle()

  publishSessions({
    revision: 2,
    sessions: [
      session('session-a', 'First session'),
      session('session-c', 'Replacement session'),
      session('session-later-updated', 'Future category update', 'later'),
    ],
  })

  const snapshot = () => ({
    selectedBeforeUpdate,
    titlesAfterUpdate: readSessionTitles(),
    selectedAfterUpdate: readSelectedTitle(),
  })

  expect(snapshot()).toEqual({
    selectedBeforeUpdate: 'Selected session',
    titlesAfterUpdate: ['First session', 'Replacement session'],
    selectedAfterUpdate: 'First session',
  })
})

it('does not scroll when an update keeps the selected row', () => {
  const scrollIntoView = vi.spyOn(HTMLElement.prototype, 'scrollIntoView')
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-a', 'First session'),
      session('session-b', 'Second session'),
    ],
  })
  scrollIntoView.mockClear()

  publishSessions({
    revision: 2,
    sessions: [
      session('session-a', 'Updated first session'),
      session('session-b', 'Updated second session'),
    ],
  })

  const snapshot = () => ({
    selectedTitle: readSelectedTitle(),
    scrollOptions: scrollIntoView.mock.calls.map(([options]) => options),
  })

  expect(snapshot()).toEqual({
    selectedTitle: 'Updated first session',
    scrollOptions: [],
  })
})

it('advances elapsed time for all rows with one shared timer', async () => {
  vi.useFakeTimers()
  vi.setSystemTime(new Date('2026-11-10T00:00:00.000Z'))
  const intervalSpy = vi.spyOn(window, 'setInterval')

  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-a', 'First session', 'needs_action', 8),
      session('session-b', 'Second session', 'needs_action', 30),
    ],
  })
  await act(async () => {
    await document.fonts.ready
    await vi.advanceTimersByTimeAsync(32)
  })
  const before = Array.from(
    container.querySelectorAll<HTMLElement>('.session-age'),
    (element) => element.textContent,
  )
  const tickMutations: MutationRecord[] = []
  const observer = new MutationObserver((records) => {
    tickMutations.push(...records)
  })
  observer.observe(container, {
    childList: true,
    characterData: true,
    subtree: true,
  })

  await act(async () => {
    await vi.advanceTimersByTimeAsync(1_000)
  })

  const afterFirstTick = Array.from(
    container.querySelectorAll<HTMLElement>('.session-age'),
    (element) => element.textContent,
  )
  await Promise.resolve()
  tickMutations.push(...observer.takeRecords())
  const tickMutationTargets = tickMutations.map((record) => {
    const target =
      record.target instanceof Element
        ? record.target
        : record.target.parentElement
    return target?.closest('.session-age')?.className ?? 'other'
  })
  observer.disconnect()

  publishSessions({
    revision: 2,
    sessions: [
      session('session-a', 'First session', 'needs_action', 9),
      session('session-b', 'Second session', 'needs_action', 31),
    ],
  })
  const afterUpdate = Array.from(
    container.querySelectorAll<HTMLElement>('.session-age'),
    (element) => element.textContent,
  )

  await act(async () => {
    await vi.advanceTimersByTimeAsync(1_968)
  })

  const snapshot = () => ({
    before,
    afterFirstTick,
    tickMutationTargets,
    afterUpdate,
    afterSecondTick: Array.from(
      container.querySelectorAll<HTMLElement>('.session-age'),
      (element) => element.textContent,
    ),
    intervalCount: intervalSpy.mock.calls.length,
  })

  expect(snapshot()).toEqual({
    before: ['8s', '30s'],
    afterFirstTick: ['9s', '31s'],
    tickMutationTargets: ['session-age', 'session-age'],
    afterUpdate: ['9s', '31s'],
    afterSecondTick: ['10s', '32s'],
    intervalCount: 1,
  })
})

it('resets elapsed time only for sessions changed by a feed update', async () => {
  vi.useFakeTimers()
  vi.setSystemTime(new Date('2026-11-10T00:00:00.000Z'))

  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-a', 'First session', 'needs_action', 8),
      session('session-b', 'Second session', 'needs_action', 30),
    ],
  })
  await act(async () => {
    await document.fonts.ready
    await vi.advanceTimersByTimeAsync(32)
    await vi.advanceTimersByTimeAsync(1_000)
  })

  publishSessions(
    {
      revision: 2,
      sessions: [
        session('session-a', 'Updated session', 'needs_action', 20),
        session('session-b', 'Second session', 'needs_action', 30),
      ],
    },
    ['session-a'],
  )
  const afterUpdate = Array.from(
    container.querySelectorAll<HTMLElement>('.session-age'),
    (element) => element.textContent,
  )

  await act(async () => {
    await vi.advanceTimersByTimeAsync(1_968)
  })

  const snapshot = () => ({
    afterUpdate,
    afterTick: Array.from(
      container.querySelectorAll<HTMLElement>('.session-age'),
      (element) => element.textContent,
    ),
  })

  expect(snapshot()).toEqual({
    afterUpdate: ['20s', '31s'],
    afterTick: ['21s', '33s'],
  })
})

it('pauses elapsed time while hidden and catches up when visible', async () => {
  vi.useFakeTimers()
  vi.setSystemTime(new Date('2026-11-10T00:00:00.000Z'))
  setVisibilityState('hidden')
  const intervalSpy = vi.spyOn(window, 'setInterval')

  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-a', 'First session', 'needs_action', 8)],
  })
  const before = container.querySelector('.session-age')?.textContent ?? null

  await act(async () => {
    await vi.advanceTimersByTimeAsync(10_000)
  })
  const whileHidden =
    container.querySelector('.session-age')?.textContent ?? null

  act(() => {
    setVisibilityState('visible')
  })

  const snapshot = () => ({
    before,
    whileHidden,
    afterVisible: container.querySelector('.session-age')?.textContent ?? null,
    intervalCount: intervalSpy.mock.calls.length,
  })
  expect(snapshot()).toEqual({
    before: '8s',
    whileHidden: '8s',
    afterVisible: '18s',
    intervalCount: 1,
  })
})

it('reloads only the selected conversation when its session changes', async () => {
  let messageReadCount = 0
  const fetcher = vi.fn<typeof fetch>()
  fetcher.mockImplementation((input) => {
    const path =
      typeof input === 'string'
        ? new URL(input, 'http://localhost').pathname
        : input instanceof URL
          ? input.pathname
          : new URL(input.url).pathname
    const body = path.endsWith('/messages')
      ? {
          messages: [
            {
              type: 'assistant',
              text:
                messageReadCount++ === 0
                  ? 'Before feed update'
                  : 'After feed update',
            },
          ],
          backgroundTasks: [],
          start: 0,
          total: 1,
          hasUnansweredProposal: false,
          activeQuestionIndex: null,
        }
      : {
          message: true,
          answerQuestion: false,
          interrupt: true,
          openInTerminal: true,
          rewind: false,
        }
    return Promise.resolve(
      new Response(JSON.stringify(body), {
        headers: { 'Content-Type': 'application/json' },
      }),
    )
  })
  vi.stubGlobal('fetch', fetcher)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-a', 'First session')],
  })
  await act(async () => {
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })

  publishSessions(
    {
      revision: 2,
      sessions: [
        session('session-a', 'First session'),
        session('session-b', 'Updated unrelated session'),
      ],
    },
    ['session-b'],
  )
  await act(async () => {
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })
  const requestsAfterUnrelatedChange = fetcher.mock.calls
    .map(([input]) => requestPath(input))
    .toSorted()

  publishSessions(
    {
      revision: 3,
      sessions: [
        session('session-a', 'Updated selected session'),
        session('session-b', 'Updated unrelated session'),
      ],
    },
    ['session-a'],
  )
  await act(async () => {
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })

  const snapshot = () => ({
    transcript: container.querySelector('.chat-assistant-message')?.textContent,
    requestsAfterUnrelatedChange,
    requestPaths: fetcher.mock.calls
      .map(([input]) => requestPath(input))
      .toSorted(),
  })

  expect(snapshot()).toEqual({
    transcript: 'After feed update',
    requestsAfterUnrelatedChange: [
      '/api/sessions/session-a/actions',
      '/api/sessions/session-a/messages',
    ],
    requestPaths: [
      '/api/sessions/session-a/actions',
      '/api/sessions/session-a/actions',
      '/api/sessions/session-a/messages',
      '/api/sessions/session-a/messages',
    ],
  })
})

it('opens a known session ID from a conversation message', async () => {
  const linkedId = '33333333-3333-4333-8333-333333333333'
  const fetcher = vi.fn<typeof fetch>()
  fetcher.mockImplementation((input) => {
    const path = new URL(requestUrl(input), 'http://localhost').pathname
    const actionsFailed = path === `/api/sessions/${linkedId}/actions`
    let body: unknown
    if (path.endsWith('/messages')) {
      body = {
        messages: [{ type: 'assistant', text: `Open ${linkedId}` }],
        backgroundTasks: [],
        start: 0,
        total: 1,
        hasUnansweredProposal: false,
        activeQuestionIndex: null,
      }
    } else if (actionsFailed) {
      body = { error: 'Action metadata is unavailable.' }
    } else {
      body = {
        message: true,
        answerQuestion: false,
        interrupt: true,
        openInTerminal: true,
        rewind: false,
      }
    }
    return Promise.resolve(
      new Response(JSON.stringify(body), {
        status: actionsFailed ? 500 : 200,
        headers: { 'Content-Type': 'application/json' },
      }),
    )
  })
  vi.stubGlobal('fetch', fetcher)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-a', 'Current session'),
      session(linkedId, 'Linked session', 'done', 12, 'example toolkit'),
    ],
  })
  await act(async () => {
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })

  const link = container.querySelector<HTMLAnchorElement>(
    '.chat-assistant-message a',
  )
  if (link === null) throw new Error('Expected a link to the known session')
  const linkTitle = link.title
  const linkClass = link.className
  const underlineStyle = getComputedStyle(link).textDecorationStyle
  act(() => {
    link.click()
  })
  await act(async () => {
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })
  await waitForComposerActions()

  const textarea = container.querySelector<HTMLTextAreaElement>(
    '.conversation-composer textarea',
  )
  const snapshot = () => ({
    selectedTitle: readConversationTitle(),
    url: window.location.search,
    replyFocused: document.activeElement === textarea,
    replyEnabled: textarea?.disabled === false,
    actionsSettled: textarea
      ?.closest<HTMLFormElement>('.conversation-composer')
      ?.getAttribute('data-actions-settled'),
    linkTitle,
    linkClass,
    underlineStyle,
  })
  expect(snapshot()).toEqual({
    selectedTitle: 'Linked session',
    url: `?session=${linkedId}&screen=conversation`,
    replyFocused: true,
    replyEnabled: true,
    actionsSettled: 'true',
    linkTitle: '',
    linkClass: 'reference-link',
    underlineStyle: 'dotted',
  })
})

it('answers an Inbox question with its request ID and selected answer', async () => {
  const requestPath = (input: Parameters<typeof fetch>[0]) =>
    typeof input === 'string'
      ? new URL(input, 'http://localhost').pathname
      : input instanceof URL
        ? input.pathname
        : new URL(input.url).pathname
  const fetcher = vi.fn<typeof fetch>()
  fetcher.mockImplementation((input) => {
    const path = requestPath(input)
    const body = path.endsWith('/messages')
      ? {
          messages: [
            {
              type: 'question',
              requestId: 'ask-request-inbox',
              questions: [
                {
                  question: 'Which cache window should be used?',
                  choices: [{ label: 'Window A' }, { label: 'Window B' }],
                  multi_select: false,
                  answer: null,
                },
              ],
            },
          ],
          backgroundTasks: [],
          start: 0,
          total: 1,
          hasUnansweredProposal: false,
          activeQuestionIndex: 0,
        }
      : path.endsWith('/actions')
        ? {
            message: true,
            answerQuestion: true,
            interrupt: true,
            openInTerminal: true,
            rewind: false,
          }
        : {}
    return Promise.resolve(
      new Response(JSON.stringify(body), {
        headers: { 'Content-Type': 'application/json' },
      }),
    )
  })
  vi.stubGlobal('fetch', fetcher)
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [session('session-question', 'Choose a cache window')],
  })
  await act(async () => {
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })

  const choiceRow = Array.from(
    container.querySelectorAll<HTMLElement>('.chat-question-choice-row'),
  ).find(
    (row) =>
      row
        .querySelector('.chat-question-choice-text')
        ?.textContent.includes('Window B') === true,
  )
  const choice = choiceRow?.querySelector<HTMLButtonElement>('button')
  if (choice === null || choice === undefined) {
    throw new Error('Expected an answer choice')
  }
  await act(async () => {
    choice.click()
    for (let index = 0; index < 12; index += 1) await Promise.resolve()
  })

  const snapshot = () => ({
    selectedTitle: readSelectedTitle(),
    requests: fetcher.mock.calls.map(([input, init]) => ({
      path: requestPath(input),
      method: init?.method ?? 'GET',
      body: init?.body ?? null,
    })),
  })

  expect(snapshot()).toEqual({
    selectedTitle: 'Choose a cache window',
    requests: [
      {
        path: '/api/sessions/session-question/messages',
        method: 'GET',
        body: null,
      },
      {
        path: '/api/sessions/session-question/actions',
        method: 'GET',
        body: null,
      },
      {
        path: '/api/sessions/session-question/answer',
        method: 'POST',
        body: '{"requestId":"ask-request-inbox","answers":{"Which cache window should be used?":"Window B"}}',
      },
      {
        path: '/api/sessions/session-question/messages',
        method: 'GET',
        body: null,
      },
      {
        path: '/api/sessions/session-question/actions',
        method: 'GET',
        body: null,
      },
    ],
  })
})

const closedSessionId = '44444444-4444-4444-8444-444444444444'

function closedSession(): Session {
  return {
    ...session(closedSessionId, 'Closed session', 'done'),
    isEnded: true,
    isClosed: true,
  }
}

// The current session mentions the closed one in its conversation.
function mockReferencedSessionFetch(
  referenced: Session[],
  // The lookup is answered once this resolves.
  answered: Promise<void> = Promise.resolve(),
) {
  vi.stubGlobal('fetch', (input: RequestInfo | URL) => {
    const path = requestPath(input)
    const closed = path.startsWith(`/api/sessions/${closedSessionId}/`)
    if (path === '/api/references') {
      return answered.then(() => mockJsonResponse({ sessions: referenced }))
    }
    if (path.endsWith('/messages')) {
      return Promise.resolve(
        mockJsonResponse({
          messages: [
            {
              type: 'assistant',
              text: closed ? 'Rotated the logs.' : `Ask ${closedSessionId}`,
            },
          ],
          backgroundTasks: [],
          start: 0,
          total: 1,
          hasUnansweredProposal: false,
          activeQuestionIndex: null,
        }),
      )
    }
    if (path.endsWith('/actions')) {
      return Promise.resolve(
        mockJsonResponse({
          message: !closed,
          answerQuestion: false,
          interrupt: !closed,
          openInTerminal: !closed,
          rewind: false,
        }),
      )
    }
    return new Promise(() => undefined)
  })
}

async function settleReferencedSession() {
  for (let index = 0; index < 3; index += 1) await flushAppUpdates()
}

function clickClosedSessionLink() {
  const link = container.querySelector<HTMLAnchorElement>(
    '.chat-assistant-message a',
  )
  if (link === null) throw new Error('Expected a link to the closed session')
  act(() => {
    link.click()
  })
}

function readOpenConversation() {
  return {
    title: container.querySelector('.conversation-pane h1')?.textContent,
    ended:
      container.querySelector('.conversation-ended-title')?.textContent ?? null,
    listedTitles: readSessionTitles(),
    url: window.location.search,
  }
}

const currentSessions = () => ({
  revision: 1,
  sessions: [session('session-a', 'Current session')],
})

it('opens a closed session named in the URL full width', async () => {
  window.history.replaceState(null, '', `?session=${closedSessionId}`)
  mockReferencedSessionFetch([closedSession()])
  renderApp()
  publishSessions(currentSessions())
  await settleReferencedSession()

  expect(readOpenConversation()).toEqual({
    title: 'Closed session',
    ended: 'This session has ended',
    listedTitles: [],
    url: `?session=${closedSessionId}&screen=conversation`,
  })
})

it('selects the first session when the ID in the URL has no record', async () => {
  window.history.replaceState(null, '', `?session=${closedSessionId}`)
  mockReferencedSessionFetch([])
  renderApp()
  publishSessions(currentSessions())
  await settleReferencedSession()

  const getActual = () => ({
    ...readOpenConversation(),
    item: readItemTitle(),
  })
  expect(getActual()).toEqual({
    title: undefined,
    item: 'Current session',
    ended: null,
    listedTitles: ['Current session'],
    url: '?session=session-a',
  })
})

it('opens a closed session from a link in a conversation', async () => {
  mockReferencedSessionFetch([closedSession()])
  renderApp()
  publishSessions(currentSessions())
  await settleReferencedSession()
  clickClosedSessionLink()
  await settleReferencedSession()

  expect(readOpenConversation()).toEqual({
    title: 'Closed session',
    ended: 'This session has ended',
    listedTitles: [],
    url: `?session=${closedSessionId}&screen=conversation`,
  })
})

// The Inbox leaves out ended sessions, whatever their category.
it('opens a listed session that ended while it awaited an answer', async () => {
  mockReferencedSessionFetch([])
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-a', 'Current session'),
      { ...session(closedSessionId, 'Ended session'), isEnded: true },
    ],
  })
  await settleReferencedSession()
  clickClosedSessionLink()
  await settleReferencedSession()

  expect(readOpenConversation()).toEqual({
    title: 'Ended session',
    ended: 'This session has ended',
    listedTitles: [],
    url: `?session=${closedSessionId}&screen=conversation`,
  })
})

it('opens a closed session clicked during its lookup once the lookup ends', async () => {
  let answerLookup: () => void = () => undefined
  mockReferencedSessionFetch(
    [closedSession()],
    new Promise<void>((resolve) => {
      answerLookup = resolve
    }),
  )
  renderApp()
  publishSessions(currentSessions())
  await settleReferencedSession()
  clickClosedSessionLink()
  await settleReferencedSession()
  const urlBeforeAnswer = window.location.search

  answerLookup()
  await settleReferencedSession()

  const getActual = () => ({ urlBeforeAnswer, after: readOpenConversation() })
  expect(getActual()).toEqual({
    urlBeforeAnswer: '?session=session-a',
    after: {
      title: 'Closed session',
      ended: 'This session has ended',
      listedTitles: [],
      url: `?session=${closedSessionId}&screen=conversation`,
    },
  })
})

it('stays on a session chosen while a clicked closed session is looked up', async () => {
  let answerLookup: () => void = () => undefined
  mockReferencedSessionFetch(
    [closedSession()],
    new Promise<void>((resolve) => {
      answerLookup = resolve
    }),
  )
  renderApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-a', 'Current session'),
      session('session-b', 'Other session'),
    ],
  })
  await settleReferencedSession()
  clickClosedSessionLink()
  const rows =
    container.querySelectorAll<HTMLButtonElement>('[data-session-row]')
  act(() => {
    rows[1]?.click()
  })

  answerLookup()
  await settleReferencedSession()

  const getActual = () => ({
    ...readOpenConversation(),
    item: readItemTitle(),
  })
  expect(getActual()).toEqual({
    title: undefined,
    item: 'Other session',
    ended: null,
    listedTitles: ['Current session', 'Other session'],
    url: '?session=session-b',
  })
})

function readPhoneScreen() {
  return {
    screen: container
      .querySelector('.agent-watch-shell')
      ?.getAttribute('data-mobile-screen'),
    title: container.querySelector('.conversation-pane h1')?.textContent,
    url: window.location.search,
  }
}

it('opens the conversation of a closed session named in the URL on a phone', async () => {
  window.history.replaceState(null, '', `?session=${closedSessionId}`)
  mockReferencedSessionFetch([closedSession()])
  renderMobileApp()
  publishSessions(currentSessions())
  await settleReferencedSession()

  expect(readPhoneScreen()).toEqual({
    screen: 'conversation',
    title: 'Closed session',
    url: `?session=${closedSessionId}&screen=conversation`,
  })
})

it.each([
  {
    name: 'opens the conversation of a listed ended session named in the URL on a phone',
    isEnded: true,
    expected: {
      screen: 'conversation',
      title: 'Listed session',
      url: `?session=${closedSessionId}&screen=conversation`,
    },
  },
  {
    name: 'stays on the Inbox for a listed running session named in the URL on a phone',
    isEnded: false,
    expected: {
      screen: 'inbox',
      title: undefined,
      url: `?session=${closedSessionId}`,
    },
  },
])('$name', async ({ isEnded, expected }) => {
  window.history.replaceState(null, '', `?session=${closedSessionId}`)
  mockReferencedSessionFetch([])
  renderMobileApp()
  publishSessions({
    revision: 1,
    sessions: [
      session('session-a', 'Current session'),
      { ...session(closedSessionId, 'Listed session'), isEnded },
    ],
  })
  await settleReferencedSession()

  expect(readPhoneScreen()).toEqual(expected)
})

it('offers no listed-only action for a closed session until it is listed again', async () => {
  window.history.replaceState(null, '', `?session=${closedSessionId}`)
  mockReferencedSessionFetch([
    { ...closedSession(), vibeMode: { mode: 'disabled' } },
  ])
  const fetcher = vi.fn(window.fetch.bind(window))
  vi.stubGlobal('fetch', fetcher)
  renderApp()
  publishSessions(currentSessions())
  await settleReferencedSession()
  act(() => {
    dispatchKey(window, 'l')
    dispatchKey(window, 'e')
  })
  await settleReferencedSession()

  const readHeader = () => ({
    star: container.querySelector('.conversation-today-toggle') !== null,
    vibe: container.querySelector('.vibe-control-trigger') !== null,
    close: container.querySelector('.conversation-close') !== null,
  })
  const unlisted = {
    header: readHeader(),
    laterMenu: document.querySelector('.later-menu') !== null,
    requests: fetcher.mock.calls
      .map(([input]) => requestPath(input))
      .filter(
        (path) =>
          path === '/api/sessions/later-options' || path.endsWith('/close'),
      ),
  }
  publishSessions({
    revision: 2,
    sessions: [
      ...currentSessions().sessions,
      {
        ...session(closedSessionId, 'Resumed session', 'done'),
        vibeMode: { mode: 'disabled' },
      },
    ],
  })
  await settleReferencedSession()

  const getActual = () => ({ unlisted, listed: readHeader() })
  expect(getActual()).toEqual({
    unlisted: {
      header: { star: false, vibe: false, close: false },
      laterMenu: false,
      requests: [],
    },
    listed: { star: true, vibe: true, close: true },
  })
})

it('shows the saved title of a closed session in its heading and links', async () => {
  const referenced = [closedSession()]
  mockReferencedSessionFetch(referenced)
  const fetchReferenced = window.fetch.bind(window)
  vi.stubGlobal('fetch', (input: RequestInfo | URL) => {
    if (requestPath(input) !== `/api/sessions/${closedSessionId}/title`) {
      return fetchReferenced(input)
    }
    referenced[0] = { ...closedSession(), title: 'Renamed session' }
    return Promise.resolve(mockJsonResponse({ ok: true }))
  })
  renderApp()
  publishSessions(currentSessions())
  await settleReferencedSession()
  clickClosedSessionLink()
  await settleReferencedSession()

  clickButton('[aria-label="Edit session title"]')
  act(() => {
    container
      .querySelector<HTMLFormElement>('.session-title-editor')
      ?.requestSubmit()
  })
  await settleReferencedSession()
  const heading = readOpenConversation().title
  clickButton('.repository-nav .nav-row-button:has([title="Current session"])')
  await settleReferencedSession()

  const getActual = () => ({
    heading,
    link: container.querySelector(
      '.chat-assistant-message .reference-link-title',
    )?.textContent,
  })
  expect(getActual()).toEqual({
    heading: 'Renamed session',
    link: 'Renamed session',
  })
})
