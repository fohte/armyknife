import '#index.css'

import { act, useRef, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import {
  NewSessionStartFrom,
  type NewSessionStartFromProps,
} from '#components/new-session-start-from'
import type { LaunchSessionRequest } from '#new-session-api'
import { NEW_SESSION_DRAFT_STORAGE_KEY } from '#new-session-draft'
import type {
  NewSessionStartFrom as StartFromChoice,
  StartFromBranch,
  StartFromPullRequest,
} from '#new-session-start-from-model'
import { exampleModelOptions } from '#new-session-story-fixtures.test'
import type { Session } from '#types'
import { type NewSessionState, useNewSession } from '#use-new-session'
import { useNewSessionStartFrom } from '#use-new-session-start-from'

const directory = { path: '/example/project', source: 'recent' as const }
const branches: StartFromBranch[] = [
  {
    name: 'feature/sample-payload',
    lastCommittedAt: '2026-05-06T11:00:00Z',
    hasWorktree: true,
    sessionIds: ['session-example-one', 'session-example-unlisted'],
  },
  {
    name: 'maintenance/sample-cleanup',
    lastCommittedAt: '2026-05-05T10:00:00Z',
    hasWorktree: true,
    sessionIds: ['session-example-one'],
  },
  {
    name: 'maintenance/sample-idle',
    lastCommittedAt: '2026-05-04T09:00:00Z',
    hasWorktree: true,
    sessionIds: [],
  },
]
const pullRequests: StartFromPullRequest[] = [
  {
    number: 23,
    title: 'Review the sample payload',
    url: 'https://github.com/example/repository/pull/23',
    branch: 'feature/sample-payload',
    isDraft: false,
    updatedAt: '2026-05-06T11:30:00Z',
  },
]
let pullRequestResponse = pullRequests
const listedSession: Session = {
  id: 'session-example-one',
  category: 'in_progress',
  isPaused: false,
  kind: null,
  title: 'Review the first sample',
  preview: null,
  elapsedSeconds: 120,
  unread: false,
  task: null,
  repo: 'example/repository',
  project: 'example/repository',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}

let container: HTMLDivElement
let root: Root | null = null
let currentState: NewSessionState | null = null
let startRequests: LaunchSessionRequest[] = []
let openedSessionIds: string[] = []
let branchRequestCount = 0
let pullRequestRequestCount = 0
let panelEscapeCount = 0
let holdBranchRequest = false
let resolveBranchRequest: ((value: Response) => void) | null = null
let holdPullRequestRequest = false
let resolvePullRequestRequest: ((value: Response) => void) | null = null
let failBranchRequest = false
let failPullRequestRequest = false

function requestCounts() {
  return { branchRequestCount, pullRequestRequestCount }
}

function requestUrl(input: RequestInfo | URL) {
  if (typeof input === 'string') return input
  if (input instanceof URL) return input.href
  return input.url
}

function StartFromHarness({ isMobile }: { isMobile: boolean }) {
  const state = useNewSession(true)
  currentState = state
  const field = useNewSessionStartFrom(
    state.selectedDirectory?.path ?? null,
    state.startFrom,
    state.setStartFrom,
  )
  const [pending, setPending] = useState(false)
  const firstMessageRef = useRef<HTMLTextAreaElement>(null)
  const props: NewSessionStartFromProps = {
    value: state.startFrom,
    branches: field.branches,
    branchesStatus: field.branchesStatus,
    pullRequests: field.pullRequests,
    pullRequestsStatus: field.pullRequestsStatus,
    sessions: [listedSession],
    isOpen: field.isOpen,
    query: field.query,
    activeKey: field.activeKey,
    isMobile,
    disabled: pending,
    now: new Date('2026-05-06T12:00:00Z'),
    onOpen: field.open,
    onClose: field.close,
    onQueryChange: field.setQuery,
    onActiveKeyChange: field.setActiveKey,
    onRetryPullRequests: field.retryPullRequests,
    onSelect: (selection) => {
      field.select(selection)
      firstMessageRef.current?.focus()
    },
    onOpenSession: (id) => openedSessionIds.push(id),
  }

  return (
    <div
      className={`new-session-panel${isMobile ? ' is-mobile' : ''}`}
      onKeyDown={(event) => {
        if (event.key === 'Escape' && !event.defaultPrevented)
          panelEscapeCount += 1
      }}
    >
      <NewSessionStartFrom {...props} />
      <textarea aria-label="First message" ref={firstMessageRef} />
      <button
        aria-label="Start session"
        disabled={pending}
        onClick={() => {
          setPending(true)
          void state.start((request) => startRequests.push(request))
        }}
        type="button"
      >
        Start session
      </button>
    </div>
  )
}

function requireElement(selector: string) {
  const element = container.querySelector(selector)
  if (!(element instanceof HTMLElement))
    throw new Error(`Missing element: ${selector}`)
  return element
}

function requireInput(selector: string) {
  const element = container.querySelector(selector)
  if (!(element instanceof HTMLInputElement))
    throw new Error(`Missing input: ${selector}`)
  return element
}

function option(title: string) {
  const row = Array.from(
    container.querySelectorAll<HTMLButtonElement>(
      '.new-session-start-from-option',
    ),
  ).find((candidate) => candidate.textContent.includes(title))
  if (row === undefined) throw new Error(`Missing Start from option: ${title}`)
  return row
}

function optionSnapshot(row: Element) {
  const icon = row.querySelector('svg')
  return {
    icon:
      icon?.classList.contains('new-session-start-from-pr-icon') === true
        ? icon.classList.contains('is-draft')
          ? 'draft-pull-request'
          : 'pull-request'
        : icon?.classList.contains('new-session-start-from-branch-icon') ===
            true
          ? 'branch'
          : 'fixed',
    title:
      row.querySelector('.new-session-start-from-option-title')?.textContent ??
      '',
    subtitle:
      row.querySelector('.new-session-start-from-option-subtitle')
        ?.textContent ?? null,
    updatedAt:
      row.querySelector('.new-session-start-from-option-when')?.textContent ??
      null,
  }
}

function response(body: unknown, status = 200) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'content-type': 'application/json' },
  })
}

async function renderHarness(
  isMobile = false,
  initialStartFrom: StartFromChoice = { kind: 'no-worktree' },
) {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
  window.localStorage.setItem(
    NEW_SESSION_DRAFT_STORAGE_KEY,
    JSON.stringify({
      version: 2,
      savedAt: '2026-05-06T12:00:00Z',
      directory,
      directoryQuery: '',
      engine: 'claude',
      selections: {
        claude: { model: null, effort: null },
        codex: { model: null, effort: null },
      },
      startFrom: initialStartFrom,
      initialMessage: '',
    }),
  )
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>((input) => {
      const url = new URL(requestUrl(input), window.location.href)
      if (url.pathname === '/api/branches') {
        branchRequestCount += 1
        if (holdBranchRequest)
          return new Promise((resolve) => {
            resolveBranchRequest = resolve
          })
        return Promise.resolve(
          failBranchRequest
            ? response({ error: 'Unavailable' }, 502)
            : response({ branches }),
        )
      }
      if (url.pathname === '/api/pull-requests') {
        pullRequestRequestCount += 1
        if (holdPullRequestRequest)
          return new Promise((resolve) => {
            resolvePullRequestRequest = resolve
          })
        return Promise.resolve(
          failPullRequestRequest
            ? response({ error: 'Unavailable' }, 502)
            : response({ pullRequests: pullRequestResponse }),
        )
      }
      if (url.pathname === '/api/model-options')
        return Promise.resolve(response(exampleModelOptions))
      if (url.pathname === '/api/directories')
        return Promise.resolve(response({ directories: [] }))
      return Promise.resolve(response({ skills: [] }))
    }),
  )
  root = createRoot(container)
  act(() => root?.render(<StartFromHarness isMobile={isMobile} />))
  await vi.waitFor(() => {
    if (currentState?.engineOptions.claude.isLoading !== false)
      throw new Error('Model options have not loaded')
  })
}

afterEach(() => {
  if (root !== null) {
    act(() => currentState?.reset())
    act(() => root?.unmount())
  }
  root = null
  currentState = null
  startRequests = []
  openedSessionIds = []
  branchRequestCount = 0
  pullRequestRequestCount = 0
  panelEscapeCount = 0
  holdBranchRequest = false
  resolveBranchRequest = null
  holdPullRequestRequest = false
  resolvePullRequestRequest = null
  failBranchRequest = false
  failPullRequestRequest = false
  pullRequestResponse = pullRequests
  container.remove()
  window.localStorage.removeItem(NEW_SESSION_DRAFT_STORAGE_KEY)
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

it.each([
  {
    name: 'desktop starts from a pull request branch',
    isMobile: false,
    choice: 'Review the sample payload',
    branch: 'feature/sample-payload',
    note: '2 sessions already use this worktree. The new session shares its files.',
  },
  {
    name: 'desktop starts from an existing branch worktree',
    isMobile: false,
    choice: 'maintenance/sample-cleanup',
    branch: 'maintenance/sample-cleanup',
    note: '1 session already uses this worktree. The new session shares its files.',
  },
  {
    name: 'iPhone starts from a pull request branch',
    isMobile: true,
    choice: 'Review the sample payload',
    branch: 'feature/sample-payload',
    note: '2 sessions already use this worktree. The new session shares its files.',
  },
  {
    name: 'iPhone starts from an existing branch worktree',
    isMobile: true,
    choice: 'maintenance/sample-cleanup',
    branch: 'maintenance/sample-cleanup',
    note: '1 session already uses this worktree. The new session shares its files.',
  },
])('$name', async ({ isMobile, choice, branch, note }) => {
  await renderHarness(isMobile)
  await userEvent.click(
    requireElement('[aria-label="Change what to start from"]'),
  )
  await vi.waitFor(() => {
    if (container.querySelectorAll('.new-session-start-from-option').length < 4)
      throw new Error('Start from options have not loaded')
  })
  await userEvent.click(option(choice))
  await userEvent.click(requireElement('[aria-label="Start session"]'))

  const snapshot = () => ({
    note: container.querySelector('.new-session-start-from-note')?.textContent,
    startRequests,
  })
  expect(snapshot()).toEqual({
    note,
    startRequests: [
      {
        directory: directory.path,
        engine: 'claude',
        worktree: true,
        branch,
        initialMessage: '',
      },
    ],
  })
})

it.each([
  {
    name: 'New worktree from main',
    choice: 'New worktree from main',
    worktree: true,
  },
  { name: 'No worktree', choice: 'No worktree', worktree: false },
])('starts from $name without a branch', async ({ choice, worktree }) => {
  await renderHarness()
  await userEvent.click(
    requireElement('[aria-label="Change what to start from"]'),
  )
  await vi.waitFor(() => {
    if (container.querySelectorAll('.new-session-start-from-option').length < 4)
      throw new Error('Start from options have not loaded')
  })
  await userEvent.click(option(choice))
  await userEvent.click(requireElement('[aria-label="Start session"]'))

  expect(startRequests).toEqual([
    {
      directory: directory.path,
      engine: 'claude',
      worktree,
      initialMessage: '',
    },
  ])
})

it('uses ArrowDown and Enter to start from the highlighted pull request', async () => {
  await renderHarness()
  await userEvent.click(
    requireElement('[aria-label="Change what to start from"]'),
  )
  await vi.waitFor(() => {
    if (container.querySelectorAll('.new-session-start-from-option').length < 4)
      throw new Error('Start from options have not loaded')
  })

  await userEvent.keyboard('{ArrowDown}{Enter}')
  await userEvent.click(requireElement('[aria-label="Start session"]'))

  expect(startRequests).toEqual([
    {
      directory: directory.path,
      engine: 'claude',
      worktree: true,
      branch: 'feature/sample-payload',
      initialMessage: '',
    },
  ])
})

it('moves through pull requests with the same branch', async () => {
  pullRequestResponse = [
    ...pullRequests,
    {
      number: 24,
      title: 'Adapt the sample payload for another target',
      url: 'https://github.com/example/repository/pull/24',
      branch: 'feature/sample-payload',
      isDraft: true,
      updatedAt: '2026-05-06T11:45:00Z',
    },
  ]
  await renderHarness()
  await userEvent.click(
    requireElement('[aria-label="Change what to start from"]'),
  )
  await vi.waitFor(() => {
    if (!option('another target').isConnected)
      throw new Error('The second pull request has not loaded')
  })

  await userEvent.keyboard('{ArrowDown}{ArrowDown}')

  const secondPullRequestSelected =
    option('another target').getAttribute('aria-selected')
  await userEvent.keyboard('{ArrowDown}')
  const followingBranchSelected = option(
    'maintenance/sample-cleanup',
  ).getAttribute('aria-selected')

  const snapshot = () => ({
    secondPullRequestSelected,
    followingBranchSelected,
  })
  expect(snapshot()).toEqual({
    secondPullRequestSelected: 'true',
    followingBranchSelected: 'true',
  })
})

it('starts from the first matching branch after filtering and pressing Enter', async () => {
  await renderHarness()
  await userEvent.click(
    requireElement('[aria-label="Change what to start from"]'),
  )
  await vi.waitFor(() => {
    if (container.querySelectorAll('.new-session-start-from-option').length < 4)
      throw new Error('Start from options have not loaded')
  })

  await userEvent.type(requireInput('[role="combobox"]'), 'cleanup')
  await userEvent.keyboard('{Enter}')
  await userEvent.click(requireElement('[aria-label="Start session"]'))

  expect(startRequests).toEqual([
    {
      directory: directory.path,
      engine: 'claude',
      worktree: true,
      branch: 'maintenance/sample-cleanup',
      initialMessage: '',
    },
  ])
})

it('lets one Escape close Start from and the next reach the panel', async () => {
  await renderHarness()
  await userEvent.click(
    requireElement('[aria-label="Change what to start from"]'),
  )
  await vi.waitFor(() => {
    if (container.querySelectorAll('.new-session-start-from-option').length < 4)
      throw new Error('Start from options have not loaded')
  })

  await userEvent.keyboard('{Escape}')
  const afterFirstEscape = {
    expanded: requireElement(
      '[aria-label="Change what to start from"]',
    ).getAttribute('aria-expanded'),
    panelEscapeCount,
  }
  await userEvent.keyboard('{Escape}')

  const snapshot = () => ({ afterFirstEscape, panelEscapeCount })
  expect(snapshot()).toEqual({
    afterFirstEscape: { expanded: 'false', panelEscapeCount: 0 },
    panelEscapeCount: 1,
  })
})

it('does not choose a fixed option while the selected pull request is loading', async () => {
  holdBranchRequest = true
  holdPullRequestRequest = true
  await renderHarness(false, {
    kind: 'pull-request',
    number: 23,
    title: 'Review the sample payload',
    branch: 'feature/sample-payload',
    isDraft: false,
  })
  await userEvent.click(
    requireElement('[aria-label="Change what to start from"]'),
  )
  await vi.waitFor(() => {
    if (
      container.querySelectorAll('.new-session-start-from-option').length !==
        2 ||
      branchRequestCount !== 2 ||
      pullRequestRequestCount !== 1 ||
      resolveBranchRequest === null ||
      resolvePullRequestRequest === null
    )
      throw new Error('Only the fixed choices should be available')
  })

  const initialHighlight =
    container.querySelector(
      '.new-session-start-from-option[aria-selected="true"]',
    )?.textContent ?? null
  await userEvent.keyboard('{Enter}')
  const remainedOpen =
    container.querySelector('[role="combobox"][aria-expanded="true"]') !== null

  await act(async () => {
    resolveBranchRequest?.(response({ branches }))
    resolvePullRequestRequest?.(response({ pullRequests }))
    await Promise.resolve()
  })
  await vi.waitFor(() => {
    if (
      option('Review the sample payload').getAttribute('aria-selected') !==
      'true'
    )
      throw new Error('The selected pull request is not highlighted')
  })

  const snapshot = () => ({
    initialHighlight,
    remainedOpen,
    activeRows: Array.from(
      container.querySelectorAll(
        '.new-session-start-from-option[aria-selected="true"]',
      ),
      optionSnapshot,
    ),
    startRequests,
  })
  expect(snapshot()).toEqual({
    initialHighlight: null,
    remainedOpen: true,
    activeRows: [
      {
        icon: 'pull-request',
        title: 'Review the sample payload',
        subtitle: '#23 feature/sample-payload · 2 sessions',
        updatedAt: '30m ago',
      },
    ],
    startRequests: [],
  })
})

it('keeps a selected pull request unhighlighted while loaded branches remain available', async () => {
  holdPullRequestRequest = true
  await renderHarness(false, {
    kind: 'pull-request',
    number: 23,
    title: 'Review the sample payload',
    branch: 'feature/sample-payload',
    isDraft: false,
  })
  await userEvent.click(
    requireElement('[aria-label="Change what to start from"]'),
  )
  await vi.waitFor(() => {
    if (
      container.querySelectorAll('.new-session-start-from-option').length !==
        5 ||
      branchRequestCount !== 2 ||
      pullRequestRequestCount !== 1 ||
      resolvePullRequestRequest === null
    )
      throw new Error(
        'Branches have not loaded while pull requests are pending',
      )
  })

  const activeRowsBeforeEnter = Array.from(
    container.querySelectorAll(
      '.new-session-start-from-option[aria-selected="true"]',
    ),
    optionSnapshot,
  )
  await userEvent.keyboard('{Enter}')

  const snapshot = () => ({
    activeRowsBeforeEnter,
    activeRowsAfterEnter: Array.from(
      container.querySelectorAll(
        '.new-session-start-from-option[aria-selected="true"]',
      ),
      optionSnapshot,
    ),
    selected: currentState?.startFrom,
    listOpen:
      container.querySelector('[role="combobox"][aria-expanded="true"]') !==
      null,
    startRequests,
  })
  expect(snapshot()).toEqual({
    activeRowsBeforeEnter: [],
    activeRowsAfterEnter: [],
    selected: {
      kind: 'pull-request',
      number: 23,
      title: 'Review the sample payload',
      branch: 'feature/sample-payload',
      isDraft: false,
    },
    listOpen: true,
    startRequests: [],
  })
})

it('keeps a selected pull request unhighlighted when pull requests fail', async () => {
  failPullRequestRequest = true
  vi.spyOn(console, 'warn').mockImplementation(() => undefined)
  await renderHarness(false, {
    kind: 'pull-request',
    number: 23,
    title: 'Review the sample payload',
    branch: 'feature/sample-payload',
    isDraft: false,
  })
  await userEvent.click(
    requireElement('[aria-label="Change what to start from"]'),
  )
  await vi.waitFor(() => {
    if (
      container.querySelector('[role="alert"]') === null ||
      container.querySelectorAll('.new-session-start-from-option').length !==
        5 ||
      branchRequestCount !== 2 ||
      pullRequestRequestCount !== 1
    )
      throw new Error('Branches have not loaded while pull requests are failed')
  })

  const activeRowsBeforeEnter = Array.from(
    container.querySelectorAll(
      '.new-session-start-from-option[aria-selected="true"]',
    ),
    optionSnapshot,
  )
  await userEvent.keyboard('{Enter}')

  const snapshot = () => ({
    activeRowsBeforeEnter,
    activeRowsAfterEnter: Array.from(
      container.querySelectorAll(
        '.new-session-start-from-option[aria-selected="true"]',
      ),
      optionSnapshot,
    ),
    selected: currentState?.startFrom,
    listOpen:
      container.querySelector('[role="combobox"][aria-expanded="true"]') !==
      null,
    startRequests,
  })
  expect(snapshot()).toEqual({
    activeRowsBeforeEnter: [],
    activeRowsAfterEnter: [],
    selected: {
      kind: 'pull-request',
      number: 23,
      title: 'Review the sample payload',
      branch: 'feature/sample-payload',
      isDraft: false,
    },
    listOpen: true,
    startRequests: [],
  })
})

it('starts arrow navigation at the first row when nothing is highlighted', async () => {
  holdBranchRequest = true
  holdPullRequestRequest = true
  await renderHarness(false, {
    kind: 'pull-request',
    number: 23,
    title: 'Review the sample payload',
    branch: 'feature/sample-payload',
    isDraft: false,
  })
  await userEvent.click(
    requireElement('[aria-label="Change what to start from"]'),
  )
  await vi.waitFor(() => {
    if (
      container.querySelectorAll('.new-session-start-from-option').length !==
        2 ||
      branchRequestCount !== 2 ||
      pullRequestRequestCount !== 1 ||
      resolveBranchRequest === null ||
      resolvePullRequestRequest === null
    )
      throw new Error('Only the fixed choices should be available')
  })

  await userEvent.keyboard('{ArrowDown}')

  const snapshot = () =>
    Array.from(
      container.querySelectorAll(
        '.new-session-start-from-option[aria-selected="true"]',
      ),
      (row) => row.textContent.trim(),
    )
  expect(snapshot()).toEqual(['New worktree from main'])

  await act(async () => {
    resolveBranchRequest?.(response({ branches }))
    resolvePullRequestRequest?.(response({ pullRequests }))
    await Promise.resolve()
  })
})

it('keeps the active branch highlighted when its pull request loads', async () => {
  holdPullRequestRequest = true
  await renderHarness()
  await userEvent.click(
    requireElement('[aria-label="Change what to start from"]'),
  )
  await vi.waitFor(() => {
    if (
      !option('feature/sample-payload').isConnected ||
      pullRequestRequestCount !== 1 ||
      resolvePullRequestRequest === null
    )
      throw new Error('The branch row has not loaded')
  })
  await userEvent.keyboard('{ArrowDown}')

  await act(async () => {
    resolvePullRequestRequest?.(response({ pullRequests }))
    await Promise.resolve()
  })
  await vi.waitFor(() => {
    if (
      option('Review the sample payload').getAttribute('aria-selected') !==
      'true'
    )
      throw new Error('The matching pull request row is not highlighted')
  })

  const rows = Array.from(
    container.querySelectorAll('.new-session-start-from-option'),
    optionSnapshot,
  )
  const matchingBranchRows = rows.filter(
    ({ icon, title, subtitle }) =>
      icon === 'branch' &&
      (title === 'feature/sample-payload' ||
        subtitle?.includes('feature/sample-payload') === true),
  )
  const snapshot = () => ({
    rows,
    matchingBranchRows,
    active: option('Review the sample payload').getAttribute('aria-selected'),
  })
  expect(snapshot()).toEqual({
    rows: [
      {
        icon: 'fixed',
        title: 'New worktree from main',
        subtitle: null,
        updatedAt: null,
      },
      {
        icon: 'fixed',
        title: 'No worktree',
        subtitle: null,
        updatedAt: null,
      },
      {
        icon: 'pull-request',
        title: 'Review the sample payload',
        subtitle: '#23 feature/sample-payload · 2 sessions',
        updatedAt: '30m ago',
      },
      {
        icon: 'branch',
        title: 'maintenance/sample-cleanup',
        subtitle: '1 session',
        updatedAt: '1d ago',
      },
      {
        icon: 'branch',
        title: 'maintenance/sample-idle',
        subtitle: 'has a worktree',
        updatedAt: '2d ago',
      },
    ],
    matchingBranchRows: [],
    active: 'true',
  })
})

it('keeps the selected branch highlighted as its pull request loads', async () => {
  holdPullRequestRequest = true
  await renderHarness(false, {
    kind: 'branch',
    branch: 'feature/sample-payload',
  })
  await userEvent.click(
    requireElement('[aria-label="Change what to start from"]'),
  )
  await vi.waitFor(() => {
    if (
      !option('feature/sample-payload').isConnected ||
      resolvePullRequestRequest === null
    )
      throw new Error('The selected branch has not loaded')
  })

  const branchSelected = option('feature/sample-payload').getAttribute(
    'aria-selected',
  )
  await act(async () => {
    resolvePullRequestRequest?.(response({ pullRequests }))
    await Promise.resolve()
  })
  await vi.waitFor(() => {
    if (
      option('Review the sample payload').getAttribute('aria-selected') !==
      'true'
    )
      throw new Error('The matching pull request is not highlighted')
  })

  const snapshot = () => ({
    branchSelected,
    pullRequestSelected: option('Review the sample payload').getAttribute(
      'aria-selected',
    ),
    rows: Array.from(
      container.querySelectorAll('.new-session-start-from-option'),
      optionSnapshot,
    ),
    matchingBranchRows: Array.from(
      container.querySelectorAll('.new-session-start-from-option'),
      optionSnapshot,
    ).filter(
      ({ icon, title, subtitle }) =>
        icon === 'branch' &&
        (title === 'feature/sample-payload' ||
          subtitle?.includes('feature/sample-payload') === true),
    ),
  })
  expect(snapshot()).toEqual({
    branchSelected: 'true',
    pullRequestSelected: 'true',
    rows: [
      {
        icon: 'fixed',
        title: 'New worktree from main',
        subtitle: null,
        updatedAt: null,
      },
      {
        icon: 'fixed',
        title: 'No worktree',
        subtitle: null,
        updatedAt: null,
      },
      {
        icon: 'pull-request',
        title: 'Review the sample payload',
        subtitle: '#23 feature/sample-payload · 2 sessions',
        updatedAt: '30m ago',
      },
      {
        icon: 'branch',
        title: 'maintenance/sample-cleanup',
        subtitle: '1 session',
        updatedAt: '1d ago',
      },
      {
        icon: 'branch',
        title: 'maintenance/sample-idle',
        subtitle: 'has a worktree',
        updatedAt: '2d ago',
      },
    ],
    matchingBranchRows: [],
  })
})

it('reuses a worktree without other sessions and keeps the message focused', async () => {
  await renderHarness()
  await userEvent.click(
    requireElement('[aria-label="Change what to start from"]'),
  )
  await vi.waitFor(() => {
    if (container.querySelectorAll('.new-session-start-from-option').length < 4)
      throw new Error('Start from options have not loaded')
  })
  await userEvent.click(option('maintenance/sample-idle'))

  const snapshot = () => ({
    note: container.querySelector('.new-session-start-from-note')?.textContent,
    focused: document.activeElement?.getAttribute('aria-label') ?? null,
    sharingSessions: Array.from(
      container.querySelectorAll('.new-session-start-from-sharer'),
      (button) => button.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    note: 'Reuses the existing worktree of this branch.',
    focused: 'First message',
    sharingSessions: [],
  })

  await userEvent.click(requireElement('[aria-label="Start session"]'))
  expect(startRequests).toEqual([
    {
      directory: directory.path,
      engine: 'claude',
      worktree: true,
      branch: 'maintenance/sample-idle',
      initialMessage: '',
    },
  ])
})

it('shows all sharing sessions in the count but links only listed sessions', async () => {
  await renderHarness()
  await userEvent.click(
    requireElement('[aria-label="Change what to start from"]'),
  )
  await vi.waitFor(() => {
    if (!option('Review the sample payload').isConnected)
      throw new Error('The pull request option has not loaded')
  })
  const rows = Array.from(
    container.querySelectorAll('.new-session-start-from-option'),
    optionSnapshot,
  )
  const matchingBranchRows = rows.filter(
    ({ icon, title, subtitle }) =>
      icon === 'branch' &&
      (title === 'feature/sample-payload' ||
        subtitle?.includes('feature/sample-payload') === true),
  )
  await userEvent.click(option('Review the sample payload'))

  const snapshot = () => ({
    rows,
    matchingBranchRows,
    note: container.querySelector('.new-session-start-from-note')?.textContent,
    sharingSessions: Array.from(
      container.querySelectorAll('.new-session-start-from-sharer'),
      (button) => button.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    rows: [
      {
        icon: 'fixed',
        title: 'New worktree from main',
        subtitle: null,
        updatedAt: null,
      },
      {
        icon: 'fixed',
        title: 'No worktree',
        subtitle: null,
        updatedAt: null,
      },
      {
        icon: 'pull-request',
        title: 'Review the sample payload',
        subtitle: '#23 feature/sample-payload · 2 sessions',
        updatedAt: '30m ago',
      },
      {
        icon: 'branch',
        title: 'maintenance/sample-cleanup',
        subtitle: '1 session',
        updatedAt: '1d ago',
      },
      {
        icon: 'branch',
        title: 'maintenance/sample-idle',
        subtitle: 'has a worktree',
        updatedAt: '2d ago',
      },
    ],
    matchingBranchRows: [],
    note: '2 sessions already use this worktree. The new session shares its files.',
    sharingSessions: ['Review the first sample'],
  })

  await userEvent.click(
    requireElement('[aria-label="Open session Review the first sample"]'),
  )
  await userEvent.click(requireElement('[aria-label="Start session"]'))
  const launchSnapshot = () => ({ openedSessionIds, startRequests })
  expect(launchSnapshot()).toEqual({
    openedSessionIds: ['session-example-one'],
    startRequests: [
      {
        directory: directory.path,
        engine: 'claude',
        worktree: true,
        branch: 'feature/sample-payload',
        initialMessage: '',
      },
    ],
  })
})

it('restores a selected pull request and its worktree sharing details', async () => {
  await renderHarness(false, {
    kind: 'pull-request',
    number: 23,
    title: 'Review the sample payload',
    branch: 'feature/sample-payload',
    isDraft: false,
  })
  await vi.waitFor(() => {
    if (
      container.querySelector('.new-session-start-from-note')?.textContent !==
      '2 sessions already use this worktree. The new session shares its files.'
    )
      throw new Error('The restored worktree details have not loaded')
  })

  const snapshot = () => ({
    field: container.querySelector('.new-session-start-from-current-title')
      ?.textContent,
    note: container.querySelector('.new-session-start-from-note')?.textContent,
    sharingSessions: Array.from(
      container.querySelectorAll('.new-session-start-from-sharer'),
      (button) => button.textContent,
    ),
    branchRequestCount,
    pullRequestRequestCount,
  })
  expect(snapshot()).toEqual({
    field: 'Review the sample payload#23 feature/sample-payload',
    note: '2 sessions already use this worktree. The new session shares its files.',
    sharingSessions: ['Review the first sample'],
    branchRequestCount: 1,
    pullRequestRequestCount: 0,
  })

  await userEvent.click(requireElement('[aria-label="Start session"]'))
  expect(startRequests).toEqual([
    {
      directory: directory.path,
      engine: 'claude',
      worktree: true,
      branch: 'feature/sample-payload',
      initialMessage: '',
    },
  ])
})

it('hides worktree details while Start from is open', async () => {
  await renderHarness(false, {
    kind: 'pull-request',
    number: 23,
    title: 'Review the sample payload',
    branch: 'feature/sample-payload',
    isDraft: false,
  })
  await userEvent.click(
    requireElement('[aria-label="Change what to start from"]'),
  )
  await vi.waitFor(() => {
    if (container.querySelectorAll('.new-session-start-from-option').length < 4)
      throw new Error('Start from options have not loaded')
  })

  const snapshot = () => ({
    note: container.querySelector('.new-session-start-from-note')?.textContent,
    sharingSessions: container.querySelectorAll(
      '.new-session-start-from-sharer',
    ).length,
  })
  expect(snapshot()).toEqual({ note: undefined, sharingSessions: 0 })
})

it('retries only pull requests', async () => {
  failPullRequestRequest = true
  await renderHarness()
  await userEvent.click(
    requireElement('[aria-label="Change what to start from"]'),
  )
  await vi.waitFor(() => {
    if (
      container.querySelector('[role="alert"]')?.textContent !==
      'Could not load pull requests.'
    )
      throw new Error('The pull request error has not loaded')
  })
  expect(requestCounts()).toEqual({
    branchRequestCount: 1,
    pullRequestRequestCount: 1,
  })

  failPullRequestRequest = false
  await userEvent.click(requireElement('.new-session-start-from-error button'))
  await vi.waitFor(() => {
    if (container.querySelectorAll('.new-session-start-from-option').length < 4)
      throw new Error('Retried pull requests have not loaded')
  })
  const snapshot = () => ({
    listOpen:
      container.querySelector('[role="combobox"][aria-expanded="true"]') !==
      null,
    focusedLabel: document.activeElement?.getAttribute('aria-label') ?? null,
    requestCounts: requestCounts(),
  })
  expect(snapshot()).toEqual({
    listOpen: true,
    focusedLabel: 'Start from',
    requestCounts: {
      branchRequestCount: 1,
      pullRequestRequestCount: 2,
    },
  })
})

it('keeps the list open and focused when its heading is clicked', async () => {
  await renderHarness()
  await userEvent.click(
    requireElement('[aria-label="Change what to start from"]'),
  )
  await vi.waitFor(() => {
    if (container.querySelectorAll('.new-session-start-from-option').length < 4)
      throw new Error('Start from options have not loaded')
  })

  await userEvent.click(requireElement('.new-session-start-from-group h2'))

  const snapshot = () => ({
    inputOpen:
      container.querySelector('[role="combobox"][aria-expanded="true"]') !==
      null,
    field:
      container.querySelector('[aria-label="Change what to start from"]') !==
      null,
    focusedLabel: document.activeElement?.getAttribute('aria-label') ?? null,
  })
  expect(snapshot()).toEqual({
    inputOpen: true,
    field: false,
    focusedLabel: 'Start from',
  })
})

it('keeps the list open and focused when a loading row is clicked', async () => {
  holdPullRequestRequest = true
  await renderHarness()
  await userEvent.click(
    requireElement('[aria-label="Change what to start from"]'),
  )
  await vi.waitFor(() => {
    if (
      container.querySelector('.new-session-start-from-skeleton') === null ||
      resolvePullRequestRequest === null
    )
      throw new Error('The pull request loading row has not loaded')
  })

  await userEvent.click(requireElement('.new-session-start-from-skeleton'))
  await act(async () => {
    resolvePullRequestRequest?.(response({ pullRequests }))
    await Promise.resolve()
  })

  const snapshot = () => ({
    inputOpen:
      container.querySelector('[role="combobox"][aria-expanded="true"]') !==
      null,
    focusedLabel: document.activeElement?.getAttribute('aria-label') ?? null,
  })
  expect(snapshot()).toEqual({
    inputOpen: true,
    focusedLabel: 'Start from',
  })
})

it('keeps the list open and focused when the pull request failure is clicked', async () => {
  failPullRequestRequest = true
  await renderHarness()
  await userEvent.click(
    requireElement('[aria-label="Change what to start from"]'),
  )
  await vi.waitFor(() => {
    if (container.querySelector('[role="alert"]') === null)
      throw new Error('The pull request error has not loaded')
  })

  await userEvent.click(requireElement('[role="alert"]'))

  const snapshot = () => ({
    inputOpen:
      container.querySelector('[role="combobox"][aria-expanded="true"]') !==
      null,
    focusedLabel: document.activeElement?.getAttribute('aria-label') ?? null,
  })
  expect(snapshot()).toEqual({
    inputOpen: true,
    focusedLabel: 'Start from',
  })
})

it('keeps the list open and focused when its blank area is clicked', async () => {
  await renderHarness()
  await userEvent.click(
    requireElement('[aria-label="Change what to start from"]'),
  )
  await vi.waitFor(() => {
    if (container.querySelectorAll('.new-session-start-from-option').length < 4)
      throw new Error('Start from options have not loaded')
  })

  await userEvent.click(requireElement('[role="listbox"]'), {
    position: { x: 8, y: 2 },
  })

  const snapshot = () => ({
    inputOpen:
      container.querySelector('[role="combobox"][aria-expanded="true"]') !==
      null,
    focusedLabel: document.activeElement?.getAttribute('aria-label') ?? null,
  })
  expect(snapshot()).toEqual({ inputOpen: true, focusedLabel: 'Start from' })
})

it('keeps rows out of the Tab order and leaves Retry reachable', async () => {
  failPullRequestRequest = true
  await renderHarness()
  await userEvent.click(
    requireElement('[aria-label="Change what to start from"]'),
  )
  await vi.waitFor(() => {
    if (container.querySelector('[role="alert"]') === null)
      throw new Error('The pull request failure has not loaded')
  })
  requireInput('[role="combobox"]').focus()
  await userEvent.tab()

  const tabStopSnapshot = () => ({
    listTabIndex: requireElement('[role="listbox"]').tabIndex,
    optionTabIndexes: Array.from(
      container.querySelectorAll<HTMLButtonElement>(
        '.new-session-start-from-option',
      ),
      (row) => row.tabIndex,
    ),
    retryTabIndex: requireElement('.new-session-start-from-error button')
      .tabIndex,
    retryFocused:
      document.activeElement ===
      requireElement('.new-session-start-from-error button'),
  })
  expect(tabStopSnapshot()).toEqual({
    listTabIndex: -1,
    optionTabIndexes: [-1, -1, -1, -1, -1],
    retryTabIndex: 0,
    retryFocused: true,
  })

  failPullRequestRequest = false
  await userEvent.keyboard('{Enter}')
  await vi.waitFor(() => {
    if (container.querySelectorAll('.new-session-start-from-option').length < 4)
      throw new Error('Retried pull requests have not loaded')
  })
  const retrySnapshot = () => ({
    listOpen:
      container.querySelector('[role="combobox"][aria-expanded="true"]') !==
      null,
    focusedLabel: document.activeElement?.getAttribute('aria-label') ?? null,
    requestCounts: requestCounts(),
  })
  expect(retrySnapshot()).toEqual({
    listOpen: true,
    focusedLabel: 'Start from',
    requestCounts: {
      branchRequestCount: 1,
      pullRequestRequestCount: 2,
    },
  })
})

it('reloads both lists each time the field opens', async () => {
  await renderHarness()
  await userEvent.click(
    requireElement('[aria-label="Change what to start from"]'),
  )
  await vi.waitFor(() => {
    if (branchRequestCount !== 1 || pullRequestRequestCount !== 1)
      throw new Error('Opening did not load both lists')
  })
  await userEvent.keyboard('{Escape}')
  await userEvent.click(
    requireElement('[aria-label="Change what to start from"]'),
  )
  await vi.waitFor(() => {
    if (branchRequestCount !== 2 || pullRequestRequestCount !== 2)
      throw new Error('Reopening did not refresh both lists')
  })
  expect(requestCounts()).toEqual({
    branchRequestCount: 2,
    pullRequestRequestCount: 2,
  })
})

it('keeps the pull request list usable when branches fail to load', async () => {
  failBranchRequest = true
  const warning = vi.spyOn(console, 'warn').mockImplementation(() => undefined)
  await renderHarness()
  await userEvent.click(
    requireElement('[aria-label="Change what to start from"]'),
  )
  await vi.waitFor(() => {
    if (container.querySelectorAll('.new-session-start-from-option').length < 3)
      throw new Error('Fixed and pull request options have not loaded')
  })

  await userEvent.type(requireInput('[role="combobox"]'), 'unlisted')

  const snapshot = () => ({
    headings: Array.from(
      container.querySelectorAll('.new-session-start-from-group h2'),
      (heading) => heading.textContent,
    ),
    emptyMessage: container.querySelector('.new-session-start-from-empty')
      ?.textContent,
    warningCount: warning.mock.calls.length,
  })
  expect(snapshot()).toEqual({
    headings: [],
    emptyMessage: 'No open pull requests or branches match.',
    warningCount: 1,
  })
})

it('shows the empty state without fixed choices for an unmatched query', async () => {
  await renderHarness()
  await userEvent.click(
    requireElement('[aria-label="Change what to start from"]'),
  )
  await vi.waitFor(() => {
    if (container.querySelectorAll('.new-session-start-from-option').length < 4)
      throw new Error('Start from options have not loaded')
  })
  await userEvent.type(requireInput('[role="combobox"]'), 'unlisted')
  await vi.waitFor(() => {
    if (
      container.querySelector('.new-session-start-from-empty')?.textContent !==
      'No open pull requests or branches match.'
    )
      throw new Error('The empty state has not loaded')
  })

  const snapshot = () => ({
    choices: container.querySelectorAll('.new-session-start-from-option')
      .length,
    headings: Array.from(
      container.querySelectorAll('.new-session-start-from-group h2'),
      (heading) => heading.textContent,
    ),
    message: container.querySelector('.new-session-start-from-empty')
      ?.textContent,
  })
  expect(snapshot()).toEqual({
    choices: 0,
    headings: [],
    message: 'No open pull requests or branches match.',
  })
})
