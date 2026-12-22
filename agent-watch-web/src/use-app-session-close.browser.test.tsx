import { ok } from 'neverthrow'
import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import type { Session } from '#types'
import { useAppSessionClose } from '#use-app-session-close'

let container: HTMLDivElement
let root: Root | null = null
let currentRequestCloseSession: ((sessionId: string) => void) | null = null
const runSessionOperation: Parameters<
  typeof useAppSessionClose
>[0]['runSessionOperation'] = () => Promise.resolve(ok(undefined))
type CloseDoneSessions = Parameters<
  typeof useAppSessionClose
>[0]['closeDoneSessions']

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
})

function SessionCloseProbe({
  sessions,
  closeDoneSessions,
}: {
  sessions: readonly Session[]
  closeDoneSessions: Parameters<
    typeof useAppSessionClose
  >[0]['closeDoneSessions']
}) {
  const { requestCloseSession } = useAppSessionClose({
    sessions,
    runSessionOperation,
    closeDoneSessions,
    openInTerminal: () => Promise.resolve(),
    setError: () => undefined,
  })
  currentRequestCloseSession = requestCloseSession

  return (
    <output>
      {sessions.map((session) => `${session.id}:${session.category}`).join(',')}
    </output>
  )
}

function makeSession(
  id: string,
  title: string,
  category: Session['category'] = 'needs_action',
): Session {
  return {
    id,
    category,
    isPaused: false,
    kind: 'Question',
    title,
    preview: null,
    elapsedSeconds: 0,
    unread: false,
    task: null,
    repo: 'sample/repository',
    project: 'sample project',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
  }
}

afterEach(() => {
  if (root !== null) {
    act(() => root?.unmount())
    root = null
  }
  container.remove()
  currentRequestCloseSession = null
  vi.unstubAllGlobals()
})

it('uses the current done session and handler through a retained close callback', () => {
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
  const originalSession = makeSession('session-updated', 'Original title')
  const initialCloseDoneSessions = vi.fn<CloseDoneSessions>(() =>
    Promise.resolve(),
  )
  const currentCloseDoneSessions = vi.fn<CloseDoneSessions>(() =>
    Promise.resolve(),
  )

  act(() => {
    root?.render(
      <SessionCloseProbe
        sessions={[originalSession]}
        closeDoneSessions={initialCloseDoneSessions}
      />,
    )
  })
  const retainedRequestCloseSession = currentRequestCloseSession
  const updatedSession = {
    ...originalSession,
    category: 'done' as const,
    title: 'Updated title',
  }
  act(() => {
    root?.render(
      <SessionCloseProbe
        sessions={[updatedSession]}
        closeDoneSessions={currentCloseDoneSessions}
      />,
    )
  })
  act(() => {
    retainedRequestCloseSession?.(updatedSession.id)
  })

  const snapshot = () => ({
    stableCloseCallback:
      retainedRequestCloseSession === currentRequestCloseSession,
    currentCloseCalls: currentCloseDoneSessions.mock.calls,
    initialCloseCalls: initialCloseDoneSessions.mock.calls,
  })
  expect(snapshot()).toEqual({
    stableCloseCallback: true,
    currentCloseCalls: [[[updatedSession], false]],
    initialCloseCalls: [],
  })
})
