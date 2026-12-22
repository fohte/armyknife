import { expect, it, vi } from 'vitest'

import { openMessageFromWorkspace } from '#app-workspace-message-navigation'
import type { SessionTabReference } from '#components/session-view-tabs'

it('requests the conversation tab before navigating to a message', () => {
  const events: string[] = []
  const setSessionTabRequest = vi.fn<(request: SessionTabReference) => void>()
  const openMessageFromNavigation =
    vi.fn<(sessionId: string, messageId: string) => void>()
  setSessionTabRequest.mockImplementation((request) => {
    events.push(`tab:${request.sessionId}:${request.tabId}`)
  })
  openMessageFromNavigation.mockImplementation((sessionId, messageId) => {
    events.push(`message:${sessionId}:${messageId}`)
  })

  openMessageFromWorkspace(
    'fixture-session',
    'fixture-message',
    setSessionTabRequest,
    openMessageFromNavigation,
  )

  expect(events).toEqual([
    'tab:fixture-session:conversation',
    'message:fixture-session:fixture-message',
  ])
})
