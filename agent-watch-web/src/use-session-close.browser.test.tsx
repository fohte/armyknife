import { ok } from 'neverthrow'
import { act, memo } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { InboxSessionListItem } from '#inbox-session-list-item'
import type { Session } from '#types'
import { useAppSessionClose } from '#use-app-session-close'

const renderCounts = new Map<string, number>()
let container: HTMLDivElement
let root: Root | null = null
const selectSession = () => undefined
const runSessionOperation: Parameters<
  typeof useAppSessionClose
>[0]['runSessionOperation'] = () => Promise.resolve(ok(undefined))

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
})

const MemoInboxSessionListItem = memo(function MemoInboxSessionListItem({
  session,
  onCloseSession,
}: {
  session: Session
  onCloseSession: (sessionId: string) => void
}) {
  renderCounts.set(session.id, (renderCounts.get(session.id) ?? 0) + 1)
  return (
    <InboxSessionListItem
      session={session}
      selectedId={null}
      onSelect={selectSession}
      isMobile={false}
      onCloseSession={onCloseSession}
    />
  )
})

function SessionRows({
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

  return (
    <>
      {sessions.map((session) => (
        <MemoInboxSessionListItem
          key={session.id}
          session={session}
          onCloseSession={requestCloseSession}
        />
      ))}
    </>
  )
}

function makeSession(id: string, title: string): Session {
  return {
    id,
    category: 'needs_action',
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
  renderCounts.clear()
  vi.unstubAllGlobals()
})

it('keeps unchanged session rows rendered once when the feed changes', () => {
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
  const unchangedSession = makeSession('session-unchanged', 'Unchanged')
  const originalSession = makeSession('session-updated', 'Original title')

  act(() => {
    root?.render(
      <SessionRows
        sessions={[unchangedSession, originalSession]}
        closeDoneSessions={() => Promise.resolve()}
      />,
    )
  })
  act(() => {
    root?.render(
      <SessionRows
        sessions={[
          unchangedSession,
          makeSession('session-updated', 'Updated title'),
        ]}
        closeDoneSessions={() => Promise.resolve()}
      />,
    )
  })

  expect(
    [...renderCounts.entries()].sort(([a], [b]) => a.localeCompare(b)),
  ).toEqual([
    ['session-unchanged', 1],
    ['session-updated', 2],
  ])
})
