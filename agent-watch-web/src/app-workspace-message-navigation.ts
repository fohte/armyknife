import type { SessionTabReference } from '#components/session-view-tabs'

export function openMessageFromWorkspace(
  sessionId: string,
  messageId: string,
  setSessionTabRequest: (request: SessionTabReference) => void,
  openMessageFromNavigation: (sessionId: string, messageId: string) => void,
) {
  setSessionTabRequest({ sessionId, tabId: 'conversation' })
  openMessageFromNavigation(sessionId, messageId)
}
