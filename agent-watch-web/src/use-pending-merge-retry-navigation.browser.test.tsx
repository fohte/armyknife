import { act, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import {
  AsyncActionFeedbackProvider,
  useOptionalAsyncActionFeedback,
} from '#async-action-feedback'
import { ConversationPaneHeader } from '#components/conversation-pane-header'
import { SessionOperationProvider } from '#session-operation-context'
import type { Session, SessionActions } from '#types'
import { usePendingMergeRetryNavigation } from '#use-pending-merge-retry-navigation'

const { copySessionIdMock } = vi.hoisted(() => ({
  copySessionIdMock: vi.fn(),
}))

vi.mock('#components/copy-session-id-control', () => ({
  CopySessionIdControl: () => null,
}))

vi.mock('#components/use-copy-session-id', () => ({
  useCopySessionId: () => ({
    status: 'idle',
    copySessionId: copySessionIdMock,
  }),
}))

const session: Session = {
  id: 'original-fixture-session',
  engine: 'claude',
  category: 'needs_action',
  isPaused: false,
  kind: 'Message',
  title: 'Original fixture session',
  preview: null,
  elapsedSeconds: 0,
  unread: false,
  task: null,
  repo: 'example/project',
  project: 'project',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}

const otherSession: Session = {
  ...session,
  id: 'other-fixture-session',
  title: 'Other fixture session',
}

const retryDepartures = [
  {
    description: 'the Board',
    button: 'Open board',
    route: {
      view: 'board' as const,
      selectedId: otherSession.id,
      conversationOpen: false,
    },
  },
  {
    description: 'the Inbox list with the same session selected',
    button: 'Back to Inbox list',
    route: {
      view: 'inbox' as const,
      selectedId: session.id,
      conversationOpen: false,
    },
  },
]

const actions: SessionActions = {
  message: true,
  answerQuestion: false,
  permission: { approve: false, reject: false },
  interrupt: false,
  openInTerminal: false,
  rewind: false,
}

function requireElement<T extends Element>(element: T | null): T {
  if (element === null) throw new Error('Expected element was not rendered')
  return element
}

function RetryNavigationHarness({
  onAction,
  departure,
}: {
  onAction: (
    action: string,
    payload?: Record<string, unknown>,
  ) => Promise<boolean>
  departure: (typeof retryDepartures)[number]
}) {
  const feedback = useOptionalAsyncActionFeedback()
  const [mergeBandTarget, setMergeBandTarget] = useState<HTMLDivElement | null>(
    null,
  )
  const [route, setRoute] = useState({
    view: 'inbox' as 'inbox' | 'board',
    selectedId: session.id,
    conversationOpen: true,
  })
  const [latestHead, setLatestHead] = useState(false)
  usePendingMergeRetryNavigation({
    isMobile: true,
    view: route.view,
    selectedId: route.selectedId,
    conversationOpen: route.conversationOpen,
    newSessionMode: null,
    sessions: [session, otherSession],
    openSessionInInbox: (id) => {
      setRoute({ view: 'inbox', selectedId: id, conversationOpen: true })
    },
  })

  const currentSession =
    route.selectedId === session.id && route.conversationOpen
      ? {
          ...session,
          pullRequest: {
            number: 42,
            state: 'Open' as const,
            owner: 'example-org',
            repo: 'example-repo',
            url: 'https://github.com/example-org/example-repo/pull/42',
            headSha: latestHead ? 'current-fixture-head' : 'old-fixture-head',
            ciState: 'Successful' as const,
            isCurrentBranch: true,
          },
        }
      : undefined

  return (
    <>
      <output data-testid="route">
        {`${route.view}:${route.selectedId}:${String(route.conversationOpen)}`}
      </output>
      <button
        type="button"
        onClick={() => {
          setLatestHead(true)
          setRoute(departure.route)
        }}
      >
        {departure.button}
      </button>
      <button
        type="button"
        onClick={() => {
          feedback?.openActivity()
        }}
      >
        Open Activity
      </button>
      <button
        type="button"
        onClick={() => {
          const actionId = feedback?.start({
            kind: 'command',
            sessionId: otherSession.id,
            sessionTitle: otherSession.title,
            command: "printf 'sample output'",
            run: () =>
              Promise.resolve({ status: 'commandFailed', exitCode: 1 }),
          })
          if (actionId !== undefined) {
            feedback?.requestCommandOutput(actionId)
          }
        }}
      >
        Show command output
      </button>
      {currentSession === undefined ? null : (
        <ConversationPaneHeader
          session={currentSession}
          actions={actions}
          isMobile
          mergeBandTarget={mergeBandTarget}
          sessionInfoOpen={false}
          openInTerminalStatus={null}
          isToday={false}
          onAction={onAction}
          onOpenInTerminal={() => undefined}
          onSelectSession={() => undefined}
          onToggleSessionInfo={() => undefined}
        />
      )}
      <div ref={setMergeBandTarget} />
    </>
  )
}

let container: HTMLDivElement
let root: Root | null = null

beforeEach(() => {
  vi.clearAllMocks()
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.unstubAllGlobals()
})

it.each(retryDepartures)(
  'returns to the original conversation before confirming an Activity retry from $description',
  async (departure) => {
    const fetchMock = vi.fn<typeof fetch>(() =>
      Promise.resolve(
        Response.json(
          { error: 'PR #42 head changed since confirmation.' },
          { status: 409 },
        ),
      ),
    )
    vi.stubGlobal('fetch', fetchMock)
    act(() => {
      root?.render(
        <AsyncActionFeedbackProvider>
          <SessionOperationProvider>
            <RetryNavigationHarness
              departure={departure}
              onAction={() => Promise.resolve(true)}
            />
          </SessionOperationProvider>
        </AsyncActionFeedbackProvider>,
      )
    })

    act(() => {
      requireElement(
        container.querySelector<HTMLButtonElement>('.merge-band-action'),
      ).click()
    })
    await act(async () => {
      const confirmation = requireElement(
        container.querySelector<HTMLElement>('[role="alertdialog"]'),
      )
      requireElement(
        [...confirmation.querySelectorAll<HTMLButtonElement>('button')].find(
          (button) => button.textContent === 'Confirm merge',
        ) ?? null,
      ).click()
      for (let attempt = 0; attempt < 20; attempt += 1) {
        if (container.querySelector('.async-action-item--failure') !== null)
          return
        await new Promise((resolve) => window.setTimeout(resolve, 0))
      }
    })

    act(() => {
      requireElement(
        [...container.querySelectorAll<HTMLButtonElement>('button')].find(
          (button) => button.textContent === departure.button,
        ) ?? null,
      ).click()
    })
    act(() => {
      requireElement(
        [...container.querySelectorAll<HTMLButtonElement>('button')].find(
          (button) => button.textContent === 'Open Activity',
        ) ?? null,
      ).click()
    })
    await act(async () => {
      requireElement(
        [
          ...container.querySelectorAll<HTMLButtonElement>(
            '.async-action-activity-list button',
          ),
        ].find((button) => button.textContent === 'Retry') ?? null,
      ).click()
      await Promise.resolve()
    })

    const snapshot = () => ({
      route: container.querySelector('[data-testid="route"]')?.textContent,
      confirmationOpen:
        container.querySelector('[role="alertdialog"]') !== null,
      headSha: container.querySelector('.pull-request-merge-head-sha')
        ?.textContent,
      requestBodies: fetchMock.mock.calls.map(([, init]) => init?.body),
      activityOpen: container.querySelector('[aria-label="Activity"]') !== null,
    })
    expect(snapshot()).toEqual({
      route: 'inbox:original-fixture-session:true',
      confirmationOpen: true,
      headSha: 'current-fixture-head',
      requestBodies: [
        JSON.stringify({
          owner: 'example-org',
          repo: 'example-repo',
          expectedHeadSha: 'old-fixture-head',
        }),
      ],
      activityOpen: false,
    })
  },
)

it('opens the command session when output is requested from another view', async () => {
  act(() => {
    root?.render(
      <AsyncActionFeedbackProvider>
        <SessionOperationProvider>
          <RetryNavigationHarness
            departure={{
              description: 'the Board',
              button: 'Open board',
              route: {
                view: 'board' as const,
                selectedId: otherSession.id,
                conversationOpen: false,
              },
            }}
            onAction={() => Promise.resolve(true)}
          />
        </SessionOperationProvider>
      </AsyncActionFeedbackProvider>,
    )
  })

  act(() => {
    requireElement(
      [...container.querySelectorAll<HTMLButtonElement>('button')].find(
        (button) => button.textContent === 'Open board',
      ) ?? null,
    ).click()
  })
  await act(async () => {
    requireElement(
      [...container.querySelectorAll<HTMLButtonElement>('button')].find(
        (button) => button.textContent === 'Show command output',
      ) ?? null,
    ).click()
    await Promise.resolve()
  })
  await act(async () => {
    for (let attempt = 0; attempt < 20; attempt += 1) {
      if (
        container.querySelector('[data-testid="route"]')?.textContent ===
        `inbox:${otherSession.id}:true`
      ) {
        return
      }
      await new Promise((resolve) => window.setTimeout(resolve, 0))
    }
  })

  expect(container.querySelector('[data-testid="route"]')?.textContent).toEqual(
    `inbox:${otherSession.id}:true`,
  )
})

function ReplacedConversationHarness() {
  const feedback = useOptionalAsyncActionFeedback()
  const [openedId, setOpenedId] = useState<string | null>(null)
  usePendingMergeRetryNavigation({
    isMobile: false,
    view: 'inbox',
    selectedId: session.id,
    conversationOpen: openedId !== null,
    newSessionMode: null,
    conversationReplaced: openedId === null,
    sessions: [session],
    openSessionInInbox: setOpenedId,
  })

  return (
    <>
      <output data-testid="opened">{openedId}</output>
      <button
        type="button"
        onClick={() => {
          const actionId = feedback?.start({
            kind: 'command',
            sessionId: session.id,
            sessionTitle: session.title,
            command: "printf 'sample output'",
            run: () =>
              Promise.resolve({ status: 'commandFailed', exitCode: 1 }),
          })
          if (actionId !== undefined) feedback?.requestCommandOutput(actionId)
        }}
      >
        Show command output
      </button>
    </>
  )
}

it('opens the conversation for command output while something else stands beside the list', async () => {
  act(() => {
    root?.render(
      <AsyncActionFeedbackProvider>
        <SessionOperationProvider>
          <ReplacedConversationHarness />
        </SessionOperationProvider>
      </AsyncActionFeedbackProvider>,
    )
  })
  await act(async () => {
    requireElement(container.querySelector('button')).click()
    await Promise.resolve()
  })

  expect(container.querySelector('[data-testid="opened"]')?.textContent).toBe(
    session.id,
  )
})
