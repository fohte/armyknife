import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import {
  ReplyNoticeToastsProvider,
  useReplyNoticeToasts,
} from '#reply-notice-toasts'
import type { Session, WaitingItem } from '#types'
import { useReplyNoticeObserver } from '#use-reply-notice-observer'

let container: HTMLDivElement
let root: Root | null = null
let visibilityDescriptor: PropertyDescriptor | undefined

function session(waitingItems: WaitingItem[] = []): Session {
  return {
    id: 'example-session',
    category: 'needs_action',
    isPaused: false,
    kind: 'Question',
    title: 'Example session',
    preview: null,
    elapsedSeconds: 0,
    unread: false,
    task: null,
    repo: 'example/repository',
    project: 'example-project',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
    isToday: true,
    waitingItems,
  }
}

function question(seq: number): WaitingItem {
  return {
    kind: 'Question',
    seq,
    since: `2030-01-01T10:00:0${String(seq)}.000Z`,
    title: `Question ${String(seq)}`,
  }
}

function Probe({
  loaded,
  snapshotRevision,
  sessions,
  openSession,
}: {
  loaded: boolean
  snapshotRevision: number
  sessions: readonly Session[]
  openSession: (sessionId: string) => void
}) {
  const toasts = useReplyNoticeToasts()
  useReplyNoticeObserver({
    loaded,
    snapshotRevision,
    sessions,
    shownSession: undefined,
    openSession,
    setSessionTabRequest: () => undefined,
  })

  return (
    <output data-testid="notice-state">
      {JSON.stringify(
        toasts?.state.entries.map(({ notice }) => ({
          sessionId: notice.sessionId,
          replyId: notice.replyId,
          detail: notice.detail,
        })) ?? [],
      )}
    </output>
  )
}

function render(
  loaded: boolean,
  snapshotRevision: number,
  sessions: readonly Session[],
  openSession = vi.fn(),
) {
  act(() => {
    root?.render(
      <ReplyNoticeToastsProvider>
        <Probe
          loaded={loaded}
          openSession={openSession}
          sessions={sessions}
          snapshotRevision={snapshotRevision}
        />
      </ReplyNoticeToastsProvider>,
    )
  })
}

function stateText() {
  return container.querySelector('[data-testid="notice-state"]')?.textContent
}

function setVisibility(state: DocumentVisibilityState) {
  Object.defineProperty(document, 'visibilityState', {
    configurable: true,
    value: state,
  })
  act(() => {
    document.dispatchEvent(new Event('visibilitychange'))
  })
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  visibilityDescriptor = Object.getOwnPropertyDescriptor(
    document,
    'visibilityState',
  )
  setVisibility('visible')
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  if (visibilityDescriptor === undefined) {
    Reflect.deleteProperty(document, 'visibilityState')
  } else {
    Object.defineProperty(document, 'visibilityState', visibilityDescriptor)
  }
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

it('uses the first loaded feed response as the initial baseline', () => {
  const existingReply = [session([question(1)])]
  render(false, 0, existingReply)
  render(true, 1, existingReply)

  expect(stateText()).toEqual('[]')
})

it('suppresses the first fresh response after resume and notifies on the next one', () => {
  const emptySessions = [session()]
  render(true, 1, emptySessions)
  setVisibility('hidden')
  setVisibility('visible')

  render(true, 1, [session([question(1)])])
  expect(stateText()).toEqual('[]')
  render(true, 2, [session([question(1)])])
  expect(stateText()).toEqual('[]')
  render(true, 3, [session([question(1), question(2)])])

  const expected = JSON.stringify([
    {
      sessionId: 'example-session',
      replyId: 'inbox-item:["example-session","Question",2]:0',
      detail: 'Question 2',
    },
  ])
  expect(stateText()).toEqual(expected)
})

it('allows a new reply after an unchanged first response on resume', () => {
  render(true, 1, [session()])
  setVisibility('hidden')
  setVisibility('visible')
  render(true, 2, [session()])
  render(true, 3, [session([question(1)])])

  const expected = JSON.stringify([
    {
      sessionId: 'example-session',
      replyId: 'inbox-item:["example-session","Question",1]:0',
      detail: 'Question 1',
    },
  ])
  expect(stateText()).toEqual(expected)
})
