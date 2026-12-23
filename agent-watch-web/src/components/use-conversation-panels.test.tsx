import { act, useEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { page } from 'vitest/browser'

import { MarkdownSessionLinksProvider } from '#components/markdown-message'
import type { WebUiLinkTarget } from '#components/markdown-session-links'
import { replaceDraftBody } from '#components/replace-draft-body.test'
import type { ReviewDocumentSummary } from '#components/review-document-summary'
import { SessionPullRequestRows } from '#components/session-pull-requests'
import { SessionViewPanelStack } from '#components/session-view-panel-stack'
import { useConversationPanels } from '#components/use-conversation-panels'
import type { BackgroundTask, Session, SessionTreeNode } from '#types'

const session: Session = {
  id: 'fixture-session',
  category: 'needs_action',
  isPaused: false,
  kind: 'Review',
  title: 'Fixture session',
  preview: null,
  elapsedSeconds: 30,
  unread: false,
  task: null,
  repo: 'fixture/toolkit',
  project: 'Fixture toolkit',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}

let container: HTMLDivElement
let root: Root | null = null

function SessionTabsHarness({
  panel,
}: {
  panel: ReturnType<typeof useConversationPanels>
}) {
  return (
    <SessionViewPanelStack
      tabs={panel.sessionTabs}
      activeTabId={panel.selectedSessionTabId}
      visitedTabIds={panel.visitedSessionTabIds}
      panels={panel.sessionTabPanels}
      onSelect={panel.selectSessionTab}
    >
      <div>Conversation</div>
    </SessionViewPanelStack>
  )
}

function PanelsHarness({
  currentSession,
  draftTabOpen = false,
  sessionInfoOpen = true,
  reviewDocumentSummaries,
  reviewDocumentError,
  onRetryReviewDocumentSummaries,
  isMobile = false,
  backgroundTasks = [],
  sessionTree = null,
  onSelectSession,
  onCloseSessionInfo,
  onAction = () => Promise.resolve(true),
}: {
  currentSession: Session
  draftTabOpen?: boolean
  sessionInfoOpen?: boolean
  reviewDocumentSummaries?: ReviewDocumentSummary[]
  reviewDocumentError?: string
  onRetryReviewDocumentSummaries?: () => void
  isMobile?: boolean
  backgroundTasks?: readonly BackgroundTask[]
  sessionTree?: readonly SessionTreeNode[] | null
  onSelectSession?: (id: string) => void
  onCloseSessionInfo?: () => void
  onAction?: (
    action: string,
    payload?: Record<string, unknown>,
  ) => Promise<boolean>
}) {
  const summaries =
    reviewDocumentSummaries ??
    (currentSession.reviewDocumentIds ?? []).map((id) => ({
      id,
      kind: 'draft' as const,
      target: { path: 'docs/retry-plan.md' },
      canSave: true,
      canFinish: true,
    }))
  const panel = useConversationPanels({
    session: currentSession,
    reviewDocumentSummaries:
      reviewDocumentError === undefined
        ? { status: 'ready', summaries }
        : { status: 'unavailable', error: reviewDocumentError },
    ...(onRetryReviewDocumentSummaries === undefined
      ? {}
      : { onRetryReviewDocumentSummaries }),
    backgroundTasks,
    sessionTree,
    sessionInfoOpen,
    ...(onSelectSession === undefined ? {} : { onSelectSession }),
    ...(onCloseSessionInfo === undefined ? {} : { onCloseSessionInfo }),
    isMobile,
    onAction,
  })
  const panelRef = useRef(panel)
  panelRef.current = panel
  useEffect(() => {
    if (draftTabOpen) panelRef.current.selectSessionTab('review-document')
  }, [draftTabOpen])
  return panel.sessionTabs.length > 1 ? (
    <SessionTabsHarness panel={panel} />
  ) : (
    <>
      {panel.sessionInfo}
      {panel.pullRequestListTarget === null
        ? null
        : createPortal(
            <SessionPullRequestRows
              pullRequests={
                currentSession.pullRequest === null
                  ? []
                  : [currentSession.pullRequest]
              }
              repo={currentSession.repo}
              isMobile={isMobile}
            />,
            panel.pullRequestListTarget,
          )}
    </>
  )
}

function requestUrl(input: RequestInfo | URL): string {
  return typeof input === 'string'
    ? input
    : input instanceof URL
      ? input.href
      : input.url
}

async function waitForState(condition: () => boolean) {
  for (let attempt = 0; attempt < 300; attempt += 1) {
    if (condition()) return
    await act(async () => {
      await new Promise((resolve) => window.setTimeout(resolve, 10))
    })
  }
  if (condition()) return
  throw new Error('The expected review document state did not appear')
}

function sectionHeadings() {
  return Array.from(
    container.querySelectorAll('.session-info h2'),
    (heading) => heading.textContent,
  )
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  container.style.display = 'flex'
  container.style.width = '480px'
  container.style.height = '720px'
  document.body.append(container)
  root = createRoot(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

it('shows a session draft tab only for sessions with an active review document', () => {
  const render = (currentSession: Session) => {
    act(() => {
      root?.render(<PanelsHarness currentSession={currentSession} />)
    })
    return {
      tabs: Array.from(
        container.querySelectorAll<HTMLButtonElement>('[role="tab"]'),
        (tab) => tab.textContent,
      ),
      selectedTab: container.querySelector('[aria-selected="true"]')
        ?.textContent,
    }
  }

  const states = [
    render(session),
    render({ ...session, reviewDocumentIds: ['fixture-review-a'] }),
    render({ ...session, reviewDocumentIds: [] }),
  ]
    .map(({ tabs, selectedTab }) => `${tabs.join(',')}|${selectedTab ?? ''}`)
    .join('\n')

  expect(states).toBe('|\nConversation,Draft|Conversation\n|')
})

it.each([
  {
    name: 'uses a single draft kind as its name',
    ids: ['fixture-review-a'],
    summaries: [
      {
        id: 'fixture-review-a',
        kind: 'pr_draft' as const,
        target: {},
        canSave: true,
        canFinish: true,
      },
    ],
    expected: ['Conversation', 'PR draft'],
  },
  {
    name: 'uses Issues when every loaded draft creates an issue',
    ids: ['fixture-review-a', 'fixture-review-b'],
    summaries: [
      {
        id: 'fixture-review-a',
        kind: 'draft' as const,
        target: { repository: 'example/project' },
        canSave: true,
        canFinish: true,
      },
      {
        id: 'fixture-review-b',
        kind: 'draft' as const,
        target: { repository: 'example/project' },
        canSave: true,
        canFinish: true,
      },
    ],
    expected: ['Conversation', 'Issues2'],
  },
  {
    name: 'uses a generic count before summaries are available',
    ids: ['fixture-review-a', 'fixture-review-b'],
    summaries: null,
    expected: ['Conversation', 'Drafts2'],
  },
])('$name', ({ ids, summaries, expected }) => {
  act(() => {
    root?.render(
      <PanelsHarness
        currentSession={{ ...session, reviewDocumentIds: ids }}
        {...(summaries === null ? {} : { reviewDocumentSummaries: summaries })}
        {...(summaries === null
          ? { reviewDocumentError: 'Fixture list error' }
          : {})}
      />,
    )
  })

  expect(
    Array.from(
      container.querySelectorAll<HTMLButtonElement>('[role="tab"]'),
      (tab) => tab.textContent,
    ),
  ).toEqual(expected)
})

const linkedTask = {
  id: 'example-open-task',
  number: 18,
  title: 'Improve request reliability',
  priority: 1,
}

const pullRequest = {
  number: 42,
  state: 'Open' as const,
  owner: 'fixture',
  repo: 'toolkit',
  title: 'Improve request reliability',
  headSha: 'fixture-head-sha',
  ciState: 'Successful' as const,
  isCurrentBranch: true,
}

const backgroundTask: BackgroundTask = {
  id: 'fixture-background-task',
  description: 'Run the request checks',
  elapsedSeconds: 10,
  kind: 'background_task',
}

it('counts completed tasks in the Tasks section and folds them into one row', () => {
  act(() => {
    root?.render(
      <PanelsHarness
        currentSession={{
          ...session,
          task: linkedTask,
          tasks: [
            linkedTask,
            {
              id: 'example-completed-task',
              number: 17,
              title: 'Document request behavior',
              priority: null,
              isClosed: true,
            },
          ],
        }}
      />,
    )
  })

  const snapshot = () => ({
    headings: sectionHeadings(),
    tasks: Array.from(
      container.querySelectorAll('.session-tasks-panel-list li'),
      (task) => task.textContent,
    ),
    completedRow: container.querySelector(
      '.session-tasks-panel-completed-toggle',
    )?.textContent,
  })

  expect(snapshot()).toEqual({
    headings: ['Tasks 2'],
    tasks: ['tq-18 Improve request reliabilityPrimary'],
    completedRow: '1 completed ›',
  })
})

it('sends the primary task change for the pressed task', async () => {
  const onAction = vi.fn(() => Promise.resolve(true))
  act(() => {
    root?.render(
      <PanelsHarness
        currentSession={{
          ...session,
          task: linkedTask,
          tasks: [
            linkedTask,
            {
              id: 'example-other-task',
              number: 19,
              title: 'Document request behavior',
              priority: null,
            },
          ],
        }}
        onAction={onAction}
      />,
    )
  })

  await act(async () => {
    container
      .querySelector<HTMLButtonElement>('[aria-label="Make tq-19 primary"]')
      ?.click()
    await Promise.resolve()
  })

  expect(onAction.mock.calls).toEqual([
    ['primary-task', { taskId: 'example-other-task' }],
  ])
})

it('stacks pull requests, running tasks, and linked tasks in one column', () => {
  act(() => {
    root?.render(
      <PanelsHarness
        currentSession={{
          ...session,
          task: linkedTask,
          pullRequest,
        }}
        backgroundTasks={[backgroundTask]}
        isMobile
      />,
    )
  })

  const snapshot = () => ({
    headings: sectionHeadings(),
    mergeDisabled:
      container.querySelector<HTMLButtonElement>(
        '.session-pr-rows button[aria-label="Merge PR #42 in fixture/toolkit"]',
      )?.disabled ?? null,
  })

  expect(snapshot()).toEqual({
    headings: ['Pull requests 1', 'Running 1', 'Tasks 1'],
    mergeDisabled: false,
  })
})

it.each([
  {
    name: 'says so when every section is empty',
    backgroundTasks: [],
    sessionInfoOpen: true,
    expected: {
      column: true,
      headings: [],
      empty: 'No session status items.',
    },
  },
  {
    name: 'omits the empty sections',
    backgroundTasks: [backgroundTask],
    sessionInfoOpen: true,
    expected: { column: true, headings: ['Running 1'], empty: null },
  },
  {
    name: 'leaves it to the desktop column to mount the info while closed',
    backgroundTasks: [backgroundTask],
    sessionInfoOpen: false,
    expected: { column: true, headings: ['Running 1'], empty: null },
  },
  {
    name: 'renders no phone sheet content while closed',
    backgroundTasks: [backgroundTask],
    sessionInfoOpen: false,
    isMobile: true,
    expected: { column: false, headings: [], empty: null },
  },
])('$name', ({ backgroundTasks, sessionInfoOpen, isMobile, expected }) => {
  act(() => {
    root?.render(
      <PanelsHarness
        currentSession={session}
        backgroundTasks={backgroundTasks}
        sessionInfoOpen={sessionInfoOpen}
        isMobile={isMobile ?? false}
      />,
    )
  })

  const snapshot = () => ({
    column: container.querySelector('.session-info') !== null,
    headings: sectionHeadings(),
    empty: container.querySelector('.session-info-empty')?.textContent ?? null,
  })

  expect(snapshot()).toEqual(expected)
})

it.each([
  {
    name: 'closes the phone sheet when a tree session is picked',
    isMobile: true,
    closeCalls: [[]],
  },
  {
    name: 'keeps the desktop column open when a tree session is picked',
    isMobile: false,
    closeCalls: [],
  },
])('$name', ({ isMobile, closeCalls }) => {
  const node: SessionTreeNode = {
    id: session.id,
    parentId: null,
    category: 'needs_action',
    isActive: true,
    kind: null,
    title: session.title,
    preview: null,
    elapsedSeconds: 30,
    task: null,
    repo: session.repo,
    vibeMode: { mode: 'disabled' },
    pullRequest: null,
  }
  const onSelectSession = vi.fn()
  const onCloseSessionInfo = vi.fn()
  act(() => {
    root?.render(
      <PanelsHarness
        currentSession={{ ...session, hasSessionTree: true }}
        sessionTree={[
          node,
          {
            ...node,
            id: 'child-session',
            parentId: session.id,
            title: 'Child session',
          },
        ]}
        isMobile={isMobile}
        onSelectSession={onSelectSession}
        onCloseSessionInfo={onCloseSessionInfo}
      />,
    )
  })

  act(() => {
    container
      .querySelector<HTMLElement>('#session-tree-row-child-session')
      ?.click()
  })

  const calls = () => ({
    headings: sectionHeadings(),
    selected: onSelectSession.mock.calls,
    closed: onCloseSessionInfo.mock.calls,
  })

  expect(calls()).toEqual({
    headings: ['Tree 2'],
    selected: [['child-session']],
    closed: closeCalls,
  })
})

it('keeps one dot per visible tree row, in its status color', () => {
  const node: SessionTreeNode = {
    id: 'root-session',
    parentId: null,
    category: 'done',
    isActive: true,
    kind: null,
    title: 'Root session',
    preview: null,
    elapsedSeconds: 30,
    task: null,
    repo: session.repo,
    vibeMode: { mode: 'disabled' },
    pullRequest: null,
  }
  function DotGroups() {
    const panel = useConversationPanels({
      session: { ...session, hasSessionTree: true },
      reviewDocumentSummaries: { status: 'ready', summaries: [] },
      backgroundTasks: [],
      sessionTree: [
        node,
        {
          ...node,
          id: session.id,
          parentId: node.id,
          category: 'needs_action',
          kind: 'Question',
        },
        {
          ...node,
          id: 'sibling-session',
          parentId: node.id,
          category: 'in_progress',
        },
        // Under a collapsed sibling, so it has no row.
        { ...node, id: 'hidden-session', parentId: 'sibling-session' },
      ],
      sessionInfoOpen: false,
      isMobile: false,
      onAction: () => Promise.resolve(true),
    })
    return <output>{JSON.stringify(panel.sessionInfoDotGroups)}</output>
  }
  act(() => {
    root?.render(<DotGroups />)
  })

  const groups: unknown = JSON.parse(
    container.querySelector('output')?.textContent ?? '',
  )
  expect(groups).toEqual([
    {
      name: 'Tree',
      dots: [
        {
          key: 'root-session',
          className: 'session-row-status category-done',
        },
        {
          key: session.id,
          className: 'session-row-status category-needs_action',
        },
        {
          key: 'sibling-session',
          className: 'session-row-status category-in_progress',
        },
      ],
    },
  ])
})

it.each(['Todo', 'Proposal'] as const)(
  'shows the legacy Crit tab for a needs_action %s session',
  (kind) => {
    act(() => {
      root?.render(
        <PanelsHarness
          currentSession={{
            ...session,
            kind,
            isWaitingForCritReview: true,
            critUrl: 'https://crit.example.test/review/fixture',
          }}
        />,
      )
    })

    const snapshot = () => ({
      tabs: Array.from(
        container.querySelectorAll<HTMLButtonElement>('[role="tab"]'),
        (tab) => ({
          label: tab.textContent,
          selected: tab.getAttribute('aria-selected'),
        }),
      ),
    })

    expect(snapshot()).toEqual({
      tabs: [
        { label: 'Conversation', selected: 'true' },
        { label: 'crit', selected: 'false' },
      ],
    })
  },
)

it('does not synthesize a legacy Crit tab outside needs_action', () => {
  act(() => {
    root?.render(
      <PanelsHarness
        currentSession={{
          ...session,
          category: 'in_progress',
          critUrl: 'https://crit.example.test/review/fixture',
        }}
      />,
    )
  })

  const snapshot = () => ({
    tabs: Array.from(
      container.querySelectorAll<HTMLButtonElement>('[role="tab"]'),
      (tab) => tab.textContent,
    ),
  })

  expect(snapshot()).toEqual({ tabs: [] })
})

it('fetches and renders the review document when the draft tab opens', async () => {
  const fetcher = vi.fn<typeof fetch>(() =>
    Promise.resolve(
      new Response(
        JSON.stringify({
          id: 'fixture-review-a',
          revision: 'fixture-revision-a',
          frontmatter: { title: 'Fixture pull request' },
          body: '**Fixture draft body**',
        }),
        { status: 200, headers: { 'Content-Type': 'application/json' } },
      ),
    ),
  )
  vi.stubGlobal('fetch', fetcher)

  act(() => {
    root?.render(
      <PanelsHarness
        currentSession={{ ...session, reviewDocumentIds: ['fixture-review-a'] }}
      />,
    )
  })
  await act(async () => {
    await new Promise((resolve) => window.setTimeout(resolve, 0))
  })
  const closedPanelRequests = fetcher.mock.calls.map(([input]) =>
    requestUrl(input),
  )

  act(() => {
    root?.render(
      <PanelsHarness
        currentSession={{ ...session, reviewDocumentIds: ['fixture-review-a'] }}
        draftTabOpen
      />,
    )
  })
  await waitForState(
    () => container.querySelector('.review-document-body') !== null,
  )

  const openPanel = () => ({
    requests: fetcher.mock.calls.map(([input]) => requestUrl(input)),
    selectedTab: container.querySelector('[aria-selected="true"]')?.textContent,
    title: container.querySelector<HTMLInputElement>(
      '.review-document-frontmatter input[type="text"]',
    )?.value,
    markdown: container.querySelector('.review-document-body strong')
      ?.textContent,
  })
  const panel = () => ({ closedPanelRequests, ...openPanel() })
  expect(panel()).toEqual({
    closedPanelRequests: [],
    requests: [
      '/api/sessions/fixture-session/review-documents/fixture-review-a',
    ],
    selectedTab: 'Draft',
    title: 'Fixture pull request',
    markdown: 'Fixture draft body',
  })
})

it('loads each selected draft and restores the previous draft when switching back', async () => {
  const requests: string[] = []
  const fetcher = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    requests.push(url)
    const isSecondDraft = url.endsWith('/fixture-review-b')
    return Promise.resolve(
      new Response(
        JSON.stringify({
          id: isSecondDraft ? 'fixture-review-b' : 'fixture-review-a',
          revision: 'fixture-revision',
          frontmatter: {
            title: isSecondDraft ? 'Second draft' : 'First draft',
          },
          body: isSecondDraft ? 'Second draft body' : 'First draft body',
        }),
        { status: 200, headers: { 'Content-Type': 'application/json' } },
      ),
    )
  })
  vi.stubGlobal('fetch', fetcher)
  const reviewDocumentSummaries: ReviewDocumentSummary[] = [
    {
      id: 'fixture-review-a',
      kind: 'pr_draft',
      target: { repository: 'example/service', branch: 'first' },
      canSave: true,
      canFinish: true,
    },
    {
      id: 'fixture-review-b',
      kind: 'issue_comment',
      target: {
        repository: 'example/web-app',
        issueNumber: 412,
        title: 'Delivery checks fail on the fourth attempt',
      },
      canSave: false,
      canFinish: false,
    },
  ]

  act(() => {
    root?.render(
      <PanelsHarness
        currentSession={{
          ...session,
          reviewDocumentIds: ['fixture-review-a', 'fixture-review-b'],
        }}
        reviewDocumentSummaries={reviewDocumentSummaries}
        draftTabOpen
      />,
    )
  })
  await waitForState(
    () =>
      container.querySelector('.review-document-body')?.textContent ===
      'First draft body',
  )
  const chooseDraft = async (name: string) => {
    await act(async () => {
      await page.getByRole('button', { name: / \/ 2 · / }).click()
    })
    await act(async () => {
      await page.getByRole('option', { name }).click()
    })
  }
  await chooseDraft(
    'Issue comment example/web-app #412 · Delivery checks fail on the fourth attempt',
  )
  await waitForState(
    () =>
      container.querySelector('.review-document-issue-comment-body')
        ?.textContent === 'Second draft body',
  )
  // The second draft was not loaded yet, so the panel was rebuilt under the row.
  const focusedAfterLoad = document.activeElement?.getAttribute('aria-label')
  await chooseDraft('PR draft example/service · first')
  await waitForState(
    () =>
      container.querySelector('.review-document-body')?.textContent ===
      'First draft body',
  )

  const selectedDraftSnapshot = () => ({
    requests,
    focusedAfterLoad,
    selectedDraft: container.querySelector('.review-draft-switcher-current')
      ?.textContent,
    body: container.querySelector('.review-document-body')?.textContent,
    reviewTab: container.querySelector('[role="tab"][aria-selected="true"]')
      ?.textContent,
  })

  expect(selectedDraftSnapshot()).toEqual({
    requests: [
      '/api/sessions/fixture-session/review-documents/fixture-review-a',
      '/api/sessions/fixture-session/review-documents/fixture-review-b',
    ],
    focusedAfterLoad:
      '2 / 2 · Issue comment example/web-app #412 · Delivery checks fail on the fourth attempt',
    selectedDraft: '1 / 2PR draftfirst',
    body: 'First draft body',
    reviewTab: 'Drafts2',
  })
})

it('selects the first draft and keeps the chosen one while it stays open', async () => {
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>((input) =>
      Promise.resolve(
        new Response(
          JSON.stringify({
            id: requestUrl(input).split('/').at(-1),
            revision: 'fixture-revision',
            frontmatter: {},
            body: 'Fixture body',
          }),
          { status: 200, headers: { 'Content-Type': 'application/json' } },
        ),
      ),
    ),
  )
  const selectedAfterRender = async (...ids: string[]) => {
    act(() => {
      root?.render(
        <PanelsHarness
          currentSession={{ ...session, reviewDocumentIds: ids }}
          reviewDocumentSummaries={ids.map((id) => ({
            id,
            kind: 'draft',
            target: { path: `${id}.md` },
            canSave: true,
            canFinish: true,
          }))}
          draftTabOpen
        />,
      )
    })
    return selected()
  }
  const selected = async () => {
    const target = () =>
      container.querySelector(
        '.review-draft-switcher-current .review-draft-switcher-name',
      )?.textContent
    await waitForState(() => target() !== undefined)
    return target()
  }

  const initial = await selectedAfterRender('fixture-a', 'fixture-b')
  await act(async () => {
    await page.getByRole('button', { name: 'Next draft' }).click()
  })
  const chosen = await selected()
  const afterOtherClosed = await selectedAfterRender('fixture-b', 'fixture-c')
  const afterChosenClosed = await selectedAfterRender('fixture-c', 'fixture-d')

  const snapshot = () => ({
    initial,
    chosen,
    afterOtherClosed,
    afterChosenClosed,
  })
  expect(snapshot()).toEqual({
    initial: 'fixture-a.md',
    chosen: 'fixture-b.md',
    afterOtherClosed: 'fixture-b.md',
    afterChosenClosed: 'fixture-c.md',
  })
})

it('preserves unsaved review edits when a preview link opens a web UI', async () => {
  const webUi: WebUiLinkTarget = {
    name: 'Canvas editor',
    url: 'http://localhost:43123/studio/',
  }
  const fetcher = vi.fn<typeof fetch>(() =>
    Promise.resolve(
      new Response(
        JSON.stringify({
          id: 'fixture-review-a',
          revision: 'fixture-revision-a',
          frontmatter: { title: 'Saved title' },
          body: '[Open canvas page](http://localhost:43123/studio/pages/sample#page-fixture)',
        }),
        { status: 200, headers: { 'Content-Type': 'application/json' } },
      ),
    ),
  )
  vi.stubGlobal('fetch', fetcher)

  function ReviewLinkHarness() {
    const panel = useConversationPanels({
      session: {
        ...session,
        reviewDocumentIds: ['fixture-review-a'],
        webUis: [webUi],
      },
      reviewDocumentSummaries: {
        status: 'ready',
        summaries: [
          {
            id: 'fixture-review-a',
            kind: 'draft',
            target: { path: 'docs/retry-plan.md' },
            canSave: true,
            canFinish: true,
          },
        ],
      },
      backgroundTasks: [],
      onAction: () => Promise.resolve(true),
    })
    return (
      <MarkdownSessionLinksProvider
        sessions={[]}
        webUis={[webUi]}
        onOpenWebUi={panel.onOpenWebUi}
      >
        <SessionTabsHarness panel={panel} />
      </MarkdownSessionLinksProvider>
    )
  }

  act(() => root?.render(<ReviewLinkHarness />))
  await act(async () => {
    await page.getByRole('tab', { name: 'Draft', exact: false }).click()
  })
  await waitForState(
    () => container.querySelector('.review-document-preview-column a') !== null,
  )
  await act(async () => {
    await page.getByRole('textbox', { name: 'title' }).fill('Unsaved title')
    await page.getByRole('button', { name: 'Preview' }).click()
    await page.getByRole('link', { name: 'Open canvas page' }).click()
  })
  await waitForState(
    () =>
      container.querySelector('iframe')?.getAttribute('src') ===
      'http://localhost:43123/studio/pages/sample#page-fixture',
  )
  await act(async () => {
    await page.getByRole('tab', { name: 'Draft', exact: false }).click()
  })
  await waitForState(
    () =>
      container.querySelector<HTMLInputElement>(
        '.review-document-frontmatter input[type="text"]',
      ) !== null,
  )
  await act(async () => {
    await new Promise((resolve) => window.setTimeout(resolve, 0))
  })

  function getState() {
    return {
      requests: fetcher.mock.calls.map(([input]) => requestUrl(input)),
      title: container.querySelector<HTMLInputElement>(
        '.review-document-frontmatter input[type="text"]',
      )?.value,
    }
  }
  expect(getState()).toEqual({
    requests: [
      '/api/sessions/fixture-session/review-documents/fixture-review-a',
    ],
    title: 'Unsaved title',
  })
})

it('saves the edited document and sends the same edits before finishing review', async () => {
  const requests: { url: string; method: string; body: unknown }[] = []
  const fetcher = vi.fn<typeof fetch>((input, init) => {
    const url = requestUrl(input)
    const method = init?.method ?? 'GET'
    const body =
      typeof init?.body === 'string' ? (JSON.parse(init.body) as unknown) : null
    requests.push({ url, method, body })
    return Promise.resolve(
      new Response(
        JSON.stringify(
          method === 'GET'
            ? {
                id: 'fixture-review-a',
                revision: 'fixture-revision-a',
                frontmatter: { title: 'Fixture title', enabled: false },
                body: 'Fixture body.',
              }
            : { success: true, revision: 'fixture-revision-b' },
        ),
        { status: 200, headers: { 'Content-Type': 'application/json' } },
      ),
    )
  })
  vi.stubGlobal('fetch', fetcher)

  act(() => {
    root?.render(
      <PanelsHarness
        currentSession={{ ...session, reviewDocumentIds: ['fixture-review-a'] }}
        draftTabOpen
      />,
    )
  })
  await waitForState(
    () => container.querySelector('.review-document-body') !== null,
  )

  await act(async () => {
    await page.getByRole('textbox', { name: 'title' }).fill('Edited title')
  })
  await act(async () => {
    await page.getByRole('checkbox', { name: 'enabled' }).click()
  })
  await act(async () => {
    await page.getByRole('button', { name: 'Edit' }).click()
  })
  act(() => {
    replaceDraftBody(container, 'Edited body.')
  })
  await act(async () => {
    await page.getByRole('button', { name: 'Preview' }).click()
  })
  await waitForState(
    () =>
      container.querySelector('.review-document-body')?.textContent ===
      'Edited body.',
  )
  expect(container.querySelector('.review-document-status')?.textContent).toBe(
    'Unsaved changes',
  )
  await act(async () => {
    await page.getByRole('button', { name: 'Save' }).click()
  })
  await waitForState(
    () =>
      requests.length === 2 &&
      container.querySelector('.review-document-status')?.textContent ===
        'Saved',
  )
  await act(async () => {
    await page.getByRole('button', { name: 'Finish' }).click()
  })
  await waitForState(() => requests.length === 3)

  expect(requests).toEqual([
    {
      url: '/api/sessions/fixture-session/review-documents/fixture-review-a',
      method: 'GET',
      body: null,
    },
    {
      url: '/api/sessions/fixture-session/review-document/save',
      method: 'POST',
      body: {
        id: 'fixture-review-a',
        revision: 'fixture-revision-a',
        frontmatter: { title: 'Edited title', enabled: true },
        body: 'Edited body.',
      },
    },
    {
      url: '/api/sessions/fixture-session/review-document/finish',
      method: 'POST',
      body: {
        id: 'fixture-review-a',
        revision: 'fixture-revision-b',
        frontmatter: { title: 'Edited title', enabled: true },
        body: 'Edited body.',
      },
    },
  ])
})

it.each([
  {
    button: 'Create issue',
    request: {
      url: '/api/sessions/fixture-session/review-document/action',
      method: 'POST',
      body: {
        id: 'fixture-new-issue',
        revision: 'fixture-revision-a',
        frontmatter: { title: 'Fixture issue title', submit: true },
        body: 'Fixture issue body.',
        action: 'create_issue',
      },
    },
  },
  {
    button: 'Send back',
    request: {
      url: '/api/sessions/fixture-session/review-document/finish',
      method: 'POST',
      body: {
        id: 'fixture-new-issue',
        revision: 'fixture-revision-a',
        frontmatter: { title: 'Fixture issue title', submit: false },
        body: 'Fixture issue body.',
      },
    },
  },
])('sends the $button request of a new issue draft', async (testCase) => {
  const requests: { url: string; method: string; body: unknown }[] = []
  const fetcher = vi.fn<typeof fetch>((input, init) => {
    const url = requestUrl(input)
    const method = init?.method ?? 'GET'
    const body =
      typeof init?.body === 'string' ? (JSON.parse(init.body) as unknown) : null
    requests.push({ url, method, body })
    if (url === '/api/repositories/sample-owner/sample-repository/labels') {
      return Promise.resolve(Response.json(['bug', 'enhancement']))
    }
    return Promise.resolve(
      Response.json(
        method === 'GET'
          ? {
              id: 'fixture-new-issue',
              revision: 'fixture-revision-a',
              frontmatter: { title: 'Fixture issue title', submit: true },
              body: 'Fixture issue body.',
            }
          : { success: true, revision: 'fixture-revision-b' },
      ),
    )
  })
  vi.stubGlobal('fetch', fetcher)

  act(() => {
    root?.render(
      <PanelsHarness
        currentSession={{
          ...session,
          reviewDocumentIds: ['fixture-new-issue'],
        }}
        reviewDocumentSummaries={[
          {
            id: 'fixture-new-issue',
            kind: 'draft',
            target: { repository: 'sample-owner/sample-repository' },
            canSave: true,
            canFinish: true,
          },
        ]}
        draftTabOpen
      />,
    )
  })
  await waitForState(
    () =>
      container.querySelector('.review-document-body') !== null &&
      requests.length === 2,
  )

  await act(async () => {
    await page.getByRole('button', { name: testCase.button }).click()
  })
  await waitForState(() => requests.length === 3)

  expect(requests).toEqual([
    {
      url: '/api/sessions/fixture-session/review-documents/fixture-new-issue',
      method: 'GET',
      body: null,
    },
    {
      url: '/api/repositories/sample-owner/sample-repository/labels',
      method: 'GET',
      body: null,
    },
    testCase.request,
  ])
})

it.each([
  { action: 'save', button: 'Save' },
  { action: 'finish', button: 'Finish' },
])(
  'shows the reload instruction and keeps edits after a $action conflict',
  async ({ action, button }) => {
    const requests: { url: string; method: string; body: unknown }[] = []
    const fetcher = vi.fn<typeof fetch>((input, init) => {
      const url = requestUrl(input)
      const method = init?.method ?? 'GET'
      const body =
        typeof init?.body === 'string'
          ? (JSON.parse(init.body) as unknown)
          : null
      requests.push({ url, method, body })
      if (method === 'GET') {
        return Promise.resolve(
          new Response(
            JSON.stringify({
              id: 'fixture-review-a',
              revision: 'fixture-revision-a',
              frontmatter: { title: 'Fixture title' },
              body: 'Fixture body.',
            }),
            { status: 200, headers: { 'Content-Type': 'application/json' } },
          ),
        )
      }
      return Promise.resolve(new Response(null, { status: 409 }))
    })
    vi.stubGlobal('fetch', fetcher)

    act(() => {
      root?.render(
        <PanelsHarness
          currentSession={{
            ...session,
            reviewDocumentIds: ['fixture-review-a'],
          }}
          draftTabOpen
        />,
      )
    })
    await waitForState(
      () => container.querySelector('.review-document-body') !== null,
    )
    await act(async () => {
      await page.getByRole('textbox', { name: 'title' }).fill('Edited title')
    })
    await act(async () => {
      await page.getByRole('button', { name: 'Edit' }).click()
    })
    act(() => {
      replaceDraftBody(container, 'Edited body.')
    })
    await waitForState(
      () =>
        Array.from(
          container.querySelectorAll('.review-document-editor .cm-line'),
          (line) => line.textContent,
        ).join('\n') === 'Edited body.',
    )
    await waitForState(
      () =>
        container.querySelector('.review-document-body')?.textContent.trim() ===
        'Edited body.',
    )
    await act(async () => {
      await page.getByRole('button', { name: 'Preview' }).click()
    })
    await waitForState(
      () =>
        container
          .querySelector<HTMLButtonElement>(
            '.review-document-view-toggle button[aria-pressed="true"]',
          )
          ?.textContent.trim() === 'Preview',
    )
    await act(async () => {
      await page.getByRole('button', { name: button }).click()
    })
    await waitForState(() => container.querySelector('[role="alert"]') !== null)

    const snapshot = () => ({
      alert: container.querySelector('[role="alert"]')?.textContent,
      title: container.querySelector<HTMLInputElement>(
        '.review-document-frontmatter input',
      )?.value,
      body: container.querySelector('.review-document-editor .cm-content')
        ?.textContent,
      status: container.querySelector('.review-document-status')?.textContent,
      requests,
    })

    expect(snapshot()).toEqual({
      alert:
        'This draft changed since you opened it. Your edits are still here; copy them before reloading to see the latest version.',
      title: 'Edited title',
      body: 'Edited body.',
      status:
        'This draft changed since you opened it. Your edits are still here; copy them before reloading to see the latest version.',
      requests: [
        {
          url: '/api/sessions/fixture-session/review-documents/fixture-review-a',
          method: 'GET',
          body: null,
        },
        {
          url: `/api/sessions/fixture-session/review-document/${action}`,
          method: 'POST',
          body: {
            id: 'fixture-review-a',
            revision: 'fixture-revision-a',
            frontmatter: { title: 'Edited title' },
            body: 'Edited body.',
          },
        },
      ],
    })
  },
)

it('refetches the review document when its active ID changes', async () => {
  const fetcher = vi
    .fn<typeof fetch>()
    .mockResolvedValueOnce(
      new Response(
        JSON.stringify({
          id: 'fixture-review-a',
          revision: 'fixture-revision-a',
          frontmatter: { title: 'First fixture' },
          body: 'First body',
        }),
        { status: 200, headers: { 'Content-Type': 'application/json' } },
      ),
    )
    .mockResolvedValueOnce(
      new Response(
        JSON.stringify({
          id: 'fixture-review-b',
          revision: 'fixture-revision-b',
          frontmatter: { title: 'Second fixture' },
          body: 'Second body',
        }),
        { status: 200, headers: { 'Content-Type': 'application/json' } },
      ),
    )
  vi.stubGlobal('fetch', fetcher)

  act(() => {
    root?.render(
      <PanelsHarness
        currentSession={{ ...session, reviewDocumentIds: ['fixture-review-a'] }}
        draftTabOpen
      />,
    )
  })
  await waitForState(
    () =>
      container.querySelector('.review-document-body')?.textContent ===
      'First body',
  )

  act(() => {
    root?.render(
      <PanelsHarness
        currentSession={{ ...session, reviewDocumentIds: ['fixture-review-b'] }}
        draftTabOpen
      />,
    )
  })
  await waitForState(
    () =>
      container.querySelector('.review-document-body')?.textContent ===
      'Second body',
  )

  const snapshot = () => ({
    requests: fetcher.mock.calls.map(([input]) => requestUrl(input)),
    title: container.querySelector<HTMLInputElement>(
      '.review-document-frontmatter input[type="text"]',
    )?.value,
    body: container.querySelector('.review-document-body')?.textContent,
  })
  expect(snapshot()).toEqual({
    requests: [
      '/api/sessions/fixture-session/review-documents/fixture-review-a',
      '/api/sessions/fixture-session/review-documents/fixture-review-b',
    ],
    title: 'Second fixture',
    body: 'Second body',
  })
})

it('follows an external draft rewrite while the panel is clean', async () => {
  let documentRequestCount = 0
  const fetcher = vi.fn<typeof fetch>(() => {
    documentRequestCount += 1
    const isUpdated = documentRequestCount > 1
    return Promise.resolve(
      Response.json({
        id: 'fixture-review-a',
        revision: isUpdated ? 'fixture-revision-b' : 'fixture-revision-a',
        frontmatter: { title: isUpdated ? 'Updated title' : 'Original title' },
        body: isUpdated ? 'Updated draft body' : 'Original draft body',
      }),
    )
  })
  vi.stubGlobal('fetch', fetcher)

  act(() => {
    root?.render(
      <PanelsHarness
        currentSession={{ ...session, reviewDocumentIds: ['fixture-review-a'] }}
        draftTabOpen
      />,
    )
  })
  await waitForState(
    () =>
      container.querySelector('.review-document-body')?.textContent ===
      'Original draft body',
  )
  act(() => {
    window.dispatchEvent(new Event('focus'))
  })
  await waitForState(
    () =>
      container.querySelector('.review-document-body')?.textContent ===
      'Updated draft body',
  )

  const snapshot = () => ({
    requests: fetcher.mock.calls.map(([input]) => requestUrl(input)),
    title: container.querySelector<HTMLInputElement>(
      '.review-document-frontmatter input',
    )?.value,
    body: container.querySelector('.review-document-body')?.textContent,
  })
  expect(snapshot()).toEqual({
    requests: [
      '/api/sessions/fixture-session/review-documents/fixture-review-a',
      '/api/sessions/fixture-session/review-documents/fixture-review-a',
    ],
    title: 'Updated title',
    body: 'Updated draft body',
  })
})

it('keeps a frontmatter-only edit after an external draft rewrite', async () => {
  let documentRequestCount = 0
  const fetcher = vi.fn<typeof fetch>(() => {
    documentRequestCount += 1
    const isUpdated = documentRequestCount > 1
    return Promise.resolve(
      Response.json({
        id: 'fixture-review-a',
        revision: isUpdated ? 'fixture-revision-b' : 'fixture-revision-a',
        frontmatter: { title: isUpdated ? 'Updated title' : 'Original title' },
        body: isUpdated ? 'Updated draft body' : 'Original draft body',
      }),
    )
  })
  vi.stubGlobal('fetch', fetcher)

  act(() => {
    root?.render(
      <PanelsHarness
        currentSession={{ ...session, reviewDocumentIds: ['fixture-review-a'] }}
        draftTabOpen
      />,
    )
  })
  await waitForState(
    () =>
      container.querySelector('.review-document-body')?.textContent ===
      'Original draft body',
  )
  await act(async () => {
    await page.getByRole('textbox', { name: 'title' }).fill('Edited title')
  })
  act(() => {
    window.dispatchEvent(new Event('review-documents-changed'))
  })
  const conflictBand = () =>
    normalizeConflictBand(
      container.querySelector('.review-document-conflict-band')?.textContent ??
        '',
    )
  await waitForState(
    () =>
      conflictBand() ===
      'Updated by the agent at <time> · your edits are keptCompare',
  )

  const snapshot = () => ({
    requests: fetcher.mock.calls.map(([input]) => requestUrl(input)),
    title: container.querySelector<HTMLInputElement>(
      '.review-document-frontmatter input',
    )?.value,
    body: container.querySelector('.review-document-body')?.textContent,
    notice: conflictBand(),
  })
  expect(snapshot()).toEqual({
    requests: [
      '/api/sessions/fixture-session/review-documents/fixture-review-a',
      '/api/sessions/fixture-session/review-documents/fixture-review-a',
    ],
    title: 'Edited title',
    body: 'Original draft body',
    notice: 'Updated by the agent at <time> · your edits are keptCompare',
  })
})

it('shows a refresh failure separately from review action errors', async () => {
  let requestCount = 0
  const fetcher = vi.fn<typeof fetch>(() => {
    requestCount += 1
    return Promise.resolve(
      requestCount === 1
        ? Response.json({
            id: 'fixture-review-a',
            revision: 'fixture-revision-a',
            frontmatter: { title: 'Original title' },
            body: 'Original draft body',
          })
        : Response.json({ error: 'Fixture refresh failed' }, { status: 500 }),
    )
  })
  vi.stubGlobal('fetch', fetcher)

  act(() => {
    root?.render(
      <PanelsHarness
        currentSession={{ ...session, reviewDocumentIds: ['fixture-review-a'] }}
        draftTabOpen
      />,
    )
  })
  await waitForState(
    () =>
      container.querySelector('.review-document-body')?.textContent ===
      'Original draft body',
  )
  act(() => {
    window.dispatchEvent(new Event('review-documents-changed'))
  })
  await waitForState(
    () =>
      container.querySelector('.review-document-refresh-error')?.textContent ===
      'Could not check for a newer draft: Fixture refresh failed',
  )

  const snapshot = () => ({
    requestCount,
    body: container.querySelector('.review-document-body')?.textContent,
    refreshError: container.querySelector('.review-document-refresh-error')
      ?.textContent,
    actionError:
      container.querySelector('.review-document-error')?.textContent ?? null,
  })
  expect(snapshot()).toEqual({
    requestCount: 2,
    body: 'Original draft body',
    refreshError: 'Could not check for a newer draft: Fixture refresh failed',
    actionError: null,
  })
})

it('creates a PR using the revision from an external rewrite', async () => {
  let documentRequestCount = 0
  const requests: Array<{
    url: string
    method: string
    body: unknown
  }> = []
  const fetcher = vi.fn<typeof fetch>((input, init) => {
    const url = requestUrl(input)
    const method = init?.method ?? 'GET'
    const body =
      typeof init?.body === 'string' ? (JSON.parse(init.body) as unknown) : null
    requests.push({ url, method, body })
    if (method !== 'GET') {
      return Promise.resolve(Response.json({ success: true }))
    }
    documentRequestCount += 1
    const isUpdated = documentRequestCount > 1
    return Promise.resolve(
      Response.json({
        id: 'fixture-review-a',
        revision: isUpdated ? 'fixture-revision-b' : 'fixture-revision-a',
        frontmatter: { title: isUpdated ? 'Updated title' : 'Original title' },
        body: isUpdated ? 'Updated pull request body' : 'Original draft body',
      }),
    )
  })
  vi.stubGlobal('fetch', fetcher)

  act(() => {
    root?.render(
      <PanelsHarness
        currentSession={{ ...session, reviewDocumentIds: ['fixture-review-a'] }}
        reviewDocumentSummaries={[
          {
            id: 'fixture-review-a',
            kind: 'pr_draft',
            target: {
              repository: 'sample-owner/sample-repo',
              branch: 'feature/example',
            },
            canSave: true,
            canFinish: true,
          },
        ]}
        draftTabOpen
      />,
    )
  })
  await waitForState(
    () =>
      container.querySelector('.review-document-body')?.textContent ===
      'Original draft body',
  )
  act(() => {
    window.dispatchEvent(new Event('review-documents-changed'))
  })
  await waitForState(
    () =>
      container.querySelector('.review-document-body')?.textContent ===
      'Updated pull request body',
  )
  await act(async () => {
    await page.getByRole('button', { name: 'Create PR' }).click()
  })
  await waitForState(() => requests.some(({ method }) => method === 'POST'))
  await waitForState(
    () =>
      container
        .querySelector('.review-document-panel')
        ?.getAttribute('data-status') === 'saved',
  )

  const snapshot = () => ({
    requests,
    body: container.querySelector('.review-document-body')?.textContent,
    alert: container.querySelector('[role="alert"]')?.textContent ?? null,
  })
  expect(snapshot()).toEqual({
    requests: [
      {
        url: '/api/sessions/fixture-session/review-documents/fixture-review-a',
        method: 'GET',
        body: null,
      },
      {
        url: '/api/sessions/fixture-session/review-documents/fixture-review-a',
        method: 'GET',
        body: null,
      },
      {
        url: '/api/sessions/fixture-session/review-document/action',
        method: 'POST',
        body: {
          id: 'fixture-review-a',
          revision: 'fixture-revision-b',
          frontmatter: { title: 'Updated title' },
          body: 'Updated pull request body',
          action: 'create_pr',
          expectedPullRequestTarget: { kind: 'new' },
        },
      },
    ],
    body: 'Updated pull request body',
    alert: null,
  })
})

it('keeps a PR action pending while a draft refresh completes', async () => {
  let documentRequestCount = 0
  let resolveRefresh: (response: Response) => void = () => undefined
  const refreshResponse = new Promise<Response>((resolve) => {
    resolveRefresh = resolve
  })
  let resolveAction: (response: Response) => void = () => undefined
  const actionResponse = new Promise<Response>((resolve) => {
    resolveAction = resolve
  })
  let markRefreshParsed: () => void = () => {}
  const refreshParsed = new Promise<void>((resolve) => {
    markRefreshParsed = resolve
  })
  let markFinalRefreshParsed: () => void = () => {}
  const finalRefreshParsed = new Promise<void>((resolve) => {
    markFinalRefreshParsed = resolve
  })
  let markActionParsed: () => void = () => {}
  const actionParsed = new Promise<void>((resolve) => {
    markActionParsed = resolve
  })
  const fetcher = vi.fn<typeof fetch>((_input, init) => {
    const method = init?.method ?? 'GET'
    if (method !== 'GET') return actionResponse
    documentRequestCount += 1
    if (documentRequestCount === 2) return refreshResponse
    if (documentRequestCount === 3) {
      const response = Response.json({
        id: 'fixture-review-a',
        revision: 'fixture-revision-d',
        frontmatter: { title: 'Latest title' },
        body: 'Latest draft body',
      })
      const parseJson = response.json.bind(response)
      response.json = async () => {
        const result: unknown = await parseJson()
        markFinalRefreshParsed()
        return result
      }
      return Promise.resolve(response)
    }
    return Promise.resolve(
      Response.json({
        id: 'fixture-review-a',
        revision: 'fixture-revision-a',
        frontmatter: { title: 'Original title' },
        body: 'Original draft body',
      }),
    )
  })
  vi.stubGlobal('fetch', fetcher)

  act(() => {
    root?.render(
      <PanelsHarness
        currentSession={{ ...session, reviewDocumentIds: ['fixture-review-a'] }}
        reviewDocumentSummaries={[
          {
            id: 'fixture-review-a',
            kind: 'pr_draft',
            target: {
              repository: 'sample-owner/sample-repo',
              branch: 'feature/example',
            },
            canSave: true,
            canFinish: true,
          },
        ]}
        draftTabOpen
      />,
    )
  })
  await waitForState(
    () =>
      container.querySelector('.review-document-body')?.textContent ===
      'Original draft body',
  )
  await act(async () => {
    await page.getByRole('button', { name: 'Create PR' }).click()
  })
  await waitForState(
    () =>
      container
        .querySelector('.review-document-panel')
        ?.getAttribute('data-status') === 'submitting',
  )
  act(() => {
    window.dispatchEvent(new Event('review-documents-changed'))
  })
  await waitForState(() => documentRequestCount === 2)

  const refreshedDocument = Response.json({
    id: 'fixture-review-a',
    revision: 'fixture-revision-b',
    frontmatter: { title: 'Updated title' },
    body: 'Updated draft body',
  })
  const parseRefreshedDocument = refreshedDocument.json.bind(refreshedDocument)
  refreshedDocument.json = async () => {
    const result: unknown = await parseRefreshedDocument()
    markRefreshParsed()
    return result
  }
  await act(async () => {
    resolveRefresh(refreshedDocument)
    await refreshParsed
    await Promise.resolve()
  })

  const observations: unknown[] = []
  observations.push({
    documentRequestCount,
    body: container.querySelector('.review-document-body')?.textContent,
    status: container
      .querySelector('.review-document-panel')
      ?.getAttribute('data-status'),
    actionDisabled: container.querySelector<HTMLButtonElement>(
      '.review-document-finish',
    )?.disabled,
  })

  const completedAction = Response.json({
    success: true,
    revision: 'fixture-revision-c',
  })
  const parseCompletedAction = completedAction.json.bind(completedAction)
  completedAction.json = async () => {
    const result: unknown = await parseCompletedAction()
    markActionParsed()
    return result
  }
  await act(async () => {
    resolveAction(completedAction)
    await actionParsed
    await Promise.resolve()
  })
  await waitForState(
    () =>
      container
        .querySelector('.review-document-panel')
        ?.getAttribute('data-status') === 'saved',
  )
  await waitForState(() => documentRequestCount === 3)
  await act(async () => {
    await finalRefreshParsed
    await Promise.resolve()
  })
  await waitForState(
    () =>
      container.querySelector('.review-document-body')?.textContent ===
      'Latest draft body',
  )
  observations.push({
    documentRequestCount,
    body: container.querySelector('.review-document-body')?.textContent,
    status: container
      .querySelector('.review-document-panel')
      ?.getAttribute('data-status'),
    actionDisabled: container.querySelector<HTMLButtonElement>(
      '.review-document-finish',
    )?.disabled,
  })

  expect(observations).toEqual([
    {
      documentRequestCount: 2,
      body: 'Original draft body',
      status: 'submitting',
      actionDisabled: true,
    },
    {
      documentRequestCount: 3,
      body: 'Latest draft body',
      status: 'idle',
      actionDisabled: false,
    },
  ])
})

it('keeps the opened draft available after a PR revision conflict', async () => {
  let documentRequestCount = 0
  let latestDocumentParsed = false
  const requests: Array<{ method: string; body: unknown }> = []
  const fetcher = vi.fn<typeof fetch>((_input, init) => {
    const method = init?.method ?? 'GET'
    const body =
      typeof init?.body === 'string' ? (JSON.parse(init.body) as unknown) : null
    requests.push({ method, body })
    if (method !== 'GET') {
      return Promise.resolve(
        Response.json(
          {
            code: 'review_document_changed',
            error: 'The draft changed after it was opened.',
          },
          { status: 409 },
        ),
      )
    }
    documentRequestCount += 1
    const response = Response.json({
      id: 'fixture-review-a',
      revision:
        documentRequestCount === 1
          ? 'fixture-revision-a'
          : 'fixture-revision-b',
      frontmatter: {
        title: documentRequestCount === 1 ? 'Original title' : 'Latest title',
      },
      body:
        documentRequestCount === 1
          ? 'Original draft body'
          : 'Latest draft body',
    })
    if (documentRequestCount === 1) return Promise.resolve(response)
    const parseResponse = response.json.bind(response)
    response.json = async () => {
      const result: unknown = await parseResponse()
      latestDocumentParsed = true
      return result
    }
    return Promise.resolve(response)
  })
  vi.stubGlobal('fetch', fetcher)

  act(() => {
    root?.render(
      <PanelsHarness
        currentSession={{ ...session, reviewDocumentIds: ['fixture-review-a'] }}
        reviewDocumentSummaries={[
          {
            id: 'fixture-review-a',
            kind: 'pr_draft',
            target: {
              repository: 'sample-owner/sample-repo',
              branch: 'feature/example',
            },
            canSave: true,
            canFinish: true,
          },
        ]}
        draftTabOpen
      />,
    )
  })
  await waitForState(
    () =>
      container.querySelector('.review-document-body')?.textContent ===
      'Original draft body',
  )
  await act(async () => {
    await page.getByRole('button', { name: 'Create PR' }).click()
  })
  await waitForState(
    () => container.querySelector('.review-document-conflict-band') !== null,
  )
  await waitForState(() => latestDocumentParsed)

  const snapshot = () => ({
    requests,
    body: container.querySelector('.review-document-body')?.textContent,
    status: container
      .querySelector('.review-document-panel')
      ?.getAttribute('data-status'),
    band: normalizeConflictBand(
      container.querySelector('.review-document-conflict-band')?.textContent ??
        '',
    ),
  })

  expect(snapshot()).toEqual({
    requests: [
      { method: 'GET', body: null },
      {
        method: 'POST',
        body: {
          id: 'fixture-review-a',
          revision: 'fixture-revision-a',
          frontmatter: { title: 'Original title' },
          body: 'Original draft body',
          action: 'create_pr',
          expectedPullRequestTarget: { kind: 'new' },
        },
      },
      { method: 'GET', body: null },
    ],
    body: 'Original draft body',
    status: 'idle',
    band: 'Updated by the agent at <time> · your edits are keptCompare',
  })
})

function normalizeConflictBand(value: string) {
  return value.replace(/ at [^·]+ ·/u, ' at <time> ·')
}

it('refreshes after an in-flight read is invalidated by a PR action', async () => {
  let documentRequestCount = 0
  let resolveStaleRefresh: (response: Response) => void = () => undefined
  const staleRefreshResponse = new Promise<Response>((resolve) => {
    resolveStaleRefresh = resolve
  })
  let markActionResponseParsed: () => void = () => {}
  const actionResponseParsed = new Promise<void>((resolve) => {
    markActionResponseParsed = resolve
  })
  let markStaleRefreshParsed: () => void = () => {}
  const staleRefreshParsed = new Promise<void>((resolve) => {
    markStaleRefreshParsed = resolve
  })
  let markLatestRefreshParsed: () => void = () => {}
  const latestRefreshParsed = new Promise<void>((resolve) => {
    markLatestRefreshParsed = resolve
  })
  const requests: Array<{ method: string; body: unknown }> = []
  const fetcher = vi.fn<typeof fetch>((_input, init) => {
    const method = init?.method ?? 'GET'
    const body =
      typeof init?.body === 'string' ? (JSON.parse(init.body) as unknown) : null
    requests.push({ method, body })
    if (method !== 'GET') {
      const response = Response.json({
        success: true,
        revision: 'fixture-revision-b',
      })
      const parseJson = response.json.bind(response)
      response.json = async () => {
        const result: unknown = await parseJson()
        markActionResponseParsed()
        return result
      }
      return Promise.resolve(response)
    }
    documentRequestCount += 1
    if (documentRequestCount === 2) return staleRefreshResponse
    if (documentRequestCount === 3) {
      const response = Response.json({
        id: 'fixture-review-a',
        revision: 'fixture-revision-c',
        frontmatter: { title: 'Latest title' },
        body: 'Latest draft body',
      })
      const parseJson = response.json.bind(response)
      response.json = async () => {
        const result: unknown = await parseJson()
        markLatestRefreshParsed()
        return result
      }
      return Promise.resolve(response)
    }
    return Promise.resolve(
      Response.json({
        id: 'fixture-review-a',
        revision: 'fixture-revision-a',
        frontmatter: { title: 'Original title' },
        body: 'Original draft body',
      }),
    )
  })
  vi.stubGlobal('fetch', fetcher)

  act(() => {
    root?.render(
      <PanelsHarness
        currentSession={{ ...session, reviewDocumentIds: ['fixture-review-a'] }}
        reviewDocumentSummaries={[
          {
            id: 'fixture-review-a',
            kind: 'pr_draft',
            target: {
              repository: 'sample-owner/sample-repo',
              branch: 'feature/example',
            },
            canSave: true,
            canFinish: true,
          },
        ]}
        draftTabOpen
      />,
    )
  })
  await waitForState(
    () =>
      container.querySelector('.review-document-body')?.textContent ===
      'Original draft body',
  )
  act(() => {
    window.dispatchEvent(new Event('focus'))
  })
  await waitForState(() => documentRequestCount === 2)
  await act(async () => {
    await page.getByRole('button', { name: 'Create PR' }).click()
  })
  await waitForState(
    () =>
      container
        .querySelector('.review-document-panel')
        ?.getAttribute('data-status') === 'saved',
  )
  await act(async () => {
    await actionResponseParsed
    await Promise.resolve()
  })
  await waitForState(() => documentRequestCount === 3)
  await act(async () => {
    await latestRefreshParsed
    await Promise.resolve()
  })

  const staleResponse = Response.json({
    id: 'fixture-review-a',
    revision: 'fixture-revision-a',
    frontmatter: { title: 'Original title' },
    body: 'Stale draft body',
  })
  const parseJson = staleResponse.json.bind(staleResponse)
  staleResponse.json = async () => {
    const result: unknown = await parseJson()
    markStaleRefreshParsed()
    return result
  }
  await act(async () => {
    resolveStaleRefresh(staleResponse)
    await staleRefreshParsed
    await Promise.resolve()
  })

  const snapshot = () => ({
    requests,
    body: container.querySelector('.review-document-body')?.textContent,
    status: container
      .querySelector('.review-document-panel')
      ?.getAttribute('data-status'),
  })
  expect(snapshot()).toEqual({
    requests: [
      { method: 'GET', body: null },
      { method: 'GET', body: null },
      {
        method: 'POST',
        body: {
          id: 'fixture-review-a',
          revision: 'fixture-revision-a',
          frontmatter: { title: 'Original title' },
          body: 'Original draft body',
          action: 'create_pr',
          expectedPullRequestTarget: { kind: 'new' },
        },
      },
      { method: 'GET', body: null },
    ],
    body: 'Latest draft body',
    status: 'idle',
  })
})

it('retries loading a draft after the request fails', async () => {
  const fetcher = vi
    .fn<typeof fetch>()
    .mockResolvedValueOnce(
      new Response(JSON.stringify({ error: 'Fixture request failed' }), {
        status: 500,
        headers: { 'Content-Type': 'application/json' },
      }),
    )
    .mockResolvedValueOnce(
      new Response(
        JSON.stringify({
          id: 'fixture-review-a',
          revision: 'fixture-revision',
          frontmatter: { title: 'Recovered fixture' },
          body: 'Recovered draft body',
        }),
        { status: 200, headers: { 'Content-Type': 'application/json' } },
      ),
    )
  vi.stubGlobal('fetch', fetcher)

  act(() => {
    root?.render(
      <PanelsHarness
        currentSession={{ ...session, reviewDocumentIds: ['fixture-review-a'] }}
        draftTabOpen
      />,
    )
  })
  await waitForState(() => container.querySelector('[role="alert"]') !== null)
  await act(async () => {
    await page.getByRole('button', { name: 'Retry draft' }).click()
  })
  await waitForState(
    () =>
      container.querySelector('.review-document-body')?.textContent ===
      'Recovered draft body',
  )

  const result = () => ({
    requests: fetcher.mock.calls.map(([input]) => requestUrl(input)),
    alert: container.querySelector('[role="alert"]')?.textContent ?? null,
    title: container.querySelector<HTMLInputElement>(
      '.review-document-frontmatter input[type="text"]',
    )?.value,
    body: container.querySelector('.review-document-body')?.textContent,
  })
  expect(result()).toEqual({
    requests: [
      '/api/sessions/fixture-session/review-documents/fixture-review-a',
      '/api/sessions/fixture-session/review-documents/fixture-review-a',
    ],
    alert: null,
    title: 'Recovered fixture',
    body: 'Recovered draft body',
  })
})

it('offers to retry when the open draft list cannot be loaded', async () => {
  const onRetryReviewDocumentSummaries = vi.fn()
  root = createRoot(container)

  act(() => {
    root?.render(
      <PanelsHarness
        currentSession={{
          ...session,
          reviewDocumentIds: ['fixture-review-a'],
        }}
        reviewDocumentError="Fixture list failure"
        onRetryReviewDocumentSummaries={onRetryReviewDocumentSummaries}
        draftTabOpen
      />,
    )
  })
  await waitForState(() => container.querySelector('[role="alert"]') !== null)

  await act(async () => {
    await page.getByRole('button', { name: 'Retry drafts' }).click()
  })

  const retryResult = () => ({
    alert: container.querySelector('[role="alert"]')?.textContent,
    retryCalls: onRetryReviewDocumentSummaries.mock.calls.length,
  })
  expect(retryResult()).toEqual({
    alert: 'Could not load open drafts: Fixture list failureRetry drafts',
    retryCalls: 1,
  })
})

it('opens a linked web UI URL in its session tab', async () => {
  const webUi: WebUiLinkTarget = {
    name: 'Canvas editor',
    url: 'http://localhost:43123/studio/',
  }
  const linkUrl = 'http://localhost:43123/studio/pages/sample#page-fakehash'
  function LinkHarness() {
    const panel = useConversationPanels({
      session: { ...session, webUis: [webUi] },
      backgroundTasks: [],
      onAction: () => Promise.resolve(true),
    })
    return (
      <>
        <button
          type="button"
          onClick={() => {
            panel.onOpenWebUi(webUi, linkUrl)
          }}
        >
          Open linked page
        </button>
        <SessionTabsHarness panel={panel} />
      </>
    )
  }

  act(() => root?.render(<LinkHarness />))
  await act(async () => {
    await page.getByRole('button', { name: 'Open linked page' }).click()
  })

  const snapshot = () => ({
    activeTab: container.querySelector('[role="tab"][aria-selected="true"]')
      ?.textContent,
    iframe: container.querySelector('iframe')?.getAttribute('src') ?? null,
  })
  expect(snapshot()).toEqual({
    activeTab: 'Canvas editor',
    iframe: 'http://localhost:43123/studio/pages/sample#page-fakehash',
  })
})

it('reopens a linked web UI URL when the same link is selected again', async () => {
  const webUi: WebUiLinkTarget = {
    name: 'Canvas editor',
    url: 'http://localhost:43123/studio/',
  }
  const linkUrl = 'http://localhost:43123/studio/pages/sample#page-fakehash'
  function LinkHarness() {
    const panel = useConversationPanels({
      session: { ...session, webUis: [webUi] },
      backgroundTasks: [],
      onAction: () => Promise.resolve(true),
    })
    return (
      <>
        <button
          type="button"
          onClick={() => {
            panel.onOpenWebUi(webUi, linkUrl)
          }}
        >
          Open linked page
        </button>
        <SessionTabsHarness panel={panel} />
      </>
    )
  }

  act(() => root?.render(<LinkHarness />))
  await act(async () => {
    await page.getByRole('button', { name: 'Open linked page' }).click()
  })
  const firstIframe = container.querySelector<HTMLIFrameElement>('iframe')
  firstIframe?.setAttribute('src', 'http://localhost:43123/studio/other')
  await act(async () => {
    await page.getByRole('button', { name: 'Open linked page' }).click()
  })

  const result = () => {
    const iframe = container.querySelector<HTMLIFrameElement>('iframe')
    return {
      iframeReplaced: iframe !== firstIframe,
      iframeUrl: iframe?.getAttribute('src') ?? null,
    }
  }
  expect(result()).toEqual({
    iframeReplaced: true,
    iframeUrl: 'http://localhost:43123/studio/pages/sample#page-fakehash',
  })
})

it('opens crit in its session tab', async () => {
  const crit: WebUiLinkTarget = {
    name: 'crit',
    url: 'http://localhost:43123/review/sample?token=local#local-page',
    exposedUrl:
      'https://crit.example.invalid/review/sample?token=exposed#exposed-page',
  }
  function CritHarness() {
    const panel = useConversationPanels({
      session: { ...session, webUis: [crit] },
      backgroundTasks: [],
      hostname: 'watch.example.invalid',
      onAction: () => Promise.resolve(true),
    })
    return (
      <>
        <button type="button" onClick={panel.onOpenCrit}>
          Review in crit
        </button>
        <SessionTabsHarness panel={panel} />
      </>
    )
  }

  act(() => root?.render(<CritHarness />))
  await act(async () => {
    await page.getByRole('button', { name: 'Review in crit' }).click()
  })

  const snapshot = () => ({
    activeTab: container.querySelector('[role="tab"][aria-selected="true"]')
      ?.textContent,
    iframe: container.querySelector('iframe')?.getAttribute('src') ?? null,
  })
  expect(snapshot()).toEqual({
    activeTab: 'crit',
    iframe:
      'https://crit.example.invalid/review/sample?token=exposed#exposed-page',
  })
})

it('does not remount a web UI tab that was registered again', () => {
  const webUi: WebUiLinkTarget = {
    name: 'crit',
    url: 'http://localhost:43123/review/sample',
  }
  function RegistrationHarness() {
    const [webUis, setWebUis] = useState<WebUiLinkTarget[]>([webUi])
    const panel = useConversationPanels({
      session: { ...session, webUis },
      backgroundTasks: [],
      onAction: () => Promise.resolve(true),
    })
    return (
      <>
        <button
          type="button"
          onClick={() => {
            panel.selectSessionTab('crit')
          }}
        >
          Open crit
        </button>
        <button
          type="button"
          onClick={() => {
            setWebUis([])
          }}
        >
          Remove crit
        </button>
        <button
          type="button"
          onClick={() => {
            setWebUis([webUi])
          }}
        >
          Register crit
        </button>
        <output>{[...panel.visitedSessionTabIds].join(',')}</output>
        <SessionTabsHarness panel={panel} />
      </>
    )
  }

  act(() => root?.render(<RegistrationHarness />))
  const click = (name: string) => {
    const button = [...container.querySelectorAll('button')].find(
      (candidate) => candidate.textContent === name,
    )
    act(() => {
      button?.click()
    })
  }
  click('Open crit')
  click('Remove crit')
  click('Register crit')

  const snapshot = () => ({
    visitedTabIds: container.querySelector('output')?.textContent,
    iframe: container.querySelector('iframe')?.getAttribute('src') ?? null,
  })
  expect(snapshot()).toEqual({
    visitedTabIds: 'conversation',
    iframe: null,
  })
})

it('opens a linked web UI in a phone session tab and returns to conversation', async () => {
  const webUi: WebUiLinkTarget = {
    name: 'Canvas editor',
    url: 'http://localhost:43123/studio/',
  }
  const linkUrl = 'http://localhost:43123/studio/pages/sample#page-fakehash'
  function MobileLinkHarness() {
    const panel = useConversationPanels({
      session: { ...session, webUis: [webUi] },
      backgroundTasks: [],
      isMobile: true,
      onAction: () => Promise.resolve(true),
    })
    return (
      <>
        <button
          type="button"
          onClick={() => {
            panel.onOpenWebUi(webUi, linkUrl)
          }}
        >
          Open linked page
        </button>
        <SessionTabsHarness panel={panel} />
      </>
    )
  }

  act(() => root?.render(<MobileLinkHarness />))
  await act(async () => {
    await page.getByRole('button', { name: 'Open linked page' }).click()
  })
  const opened = {
    activeTab: container.querySelector('[role="tab"][aria-selected="true"]')
      ?.textContent,
    iframe: container.querySelector('iframe')?.getAttribute('src') ?? null,
  }
  await act(async () => {
    await page.getByRole('tab', { name: 'Conversation', exact: false }).click()
  })

  const snapshot = () => ({
    opened,
    webUiPanel: (() => {
      const panel = container
        .querySelector('iframe')
        ?.closest('.session-view-panel-content')
      return {
        ariaHidden: panel?.getAttribute('aria-hidden') ?? null,
        inert: panel?.hasAttribute('inert') ?? false,
      }
    })(),
  })
  expect(snapshot()).toEqual({
    opened: {
      activeTab: 'Canvas editor',
      iframe: 'http://localhost:43123/studio/pages/sample#page-fakehash',
    },
    webUiPanel: { ariaHidden: 'true', inert: true },
  })
})

it('closes the open row when the session changes', () => {
  const currentSession = {
    ...session,
    tasks: [
      {
        id: 'example-completed-task',
        number: 17,
        title: 'Document request behavior',
        priority: null,
        isClosed: true,
      },
    ],
  }
  const render = (id: string) => {
    act(() => {
      root?.render(<PanelsHarness currentSession={{ ...currentSession, id }} />)
    })
  }
  const completedRow = () =>
    container.querySelector<HTMLButtonElement>(
      '.session-tasks-panel-completed-toggle',
    )
  render('fixture-session')
  act(() => {
    completedRow()?.click()
  })
  const opened = completedRow() === null

  render('fixture-other-session')

  const snapshot = () => ({
    opened,
    completedRow: completedRow()?.textContent,
  })
  expect(snapshot()).toEqual({ opened: true, completedRow: '1 completed ›' })
})
