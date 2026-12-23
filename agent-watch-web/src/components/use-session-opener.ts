import { useContext } from 'react'

import { ReferencedSessionsContext } from '#referenced-sessions'
import type { SessionLinkTarget } from '#types'

export function sessionHref(id: string) {
  return `?session=${encodeURIComponent(id)}`
}

// How to open a session that was referred to, given what the session list says
// about it. The view's handler opens only the sessions of its Inbox, which
// leaves out ended ones.
export function useSessionOpener(
  onSelectSession: ((id: string) => void) | undefined,
) {
  const references = useContext(ReferencedSessionsContext)
  return (listed: SessionLinkTarget | undefined) =>
    references !== null && (listed === undefined || listed.isEnded === true)
      ? references.open
      : onSelectSession
}
