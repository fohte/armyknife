import { useCallback, useState } from 'react'

import type { SessionTabReference } from '#components/session-view-tabs'

type UseSessionViewLayoutOptions = {
  selectedSessionId: string | null
  sessionInfoOpen: boolean
}

export function useSessionViewLayout({
  selectedSessionId,
  sessionInfoOpen,
}: UseSessionViewLayoutOptions) {
  const [activeSessionView, setActiveSessionView] =
    useState<SessionTabReference | null>(null)
  const [sessionTabRequest, setSessionTabRequest] =
    useState<SessionTabReference | null>(null)
  const [manualInboxCollapsed, setManualInboxCollapsed] = useState<
    boolean | null
  >(null)
  const sessionTabCollapsesInbox =
    activeSessionView?.sessionId === selectedSessionId &&
    activeSessionView.tabId !== 'conversation'
  const inboxCollapsed =
    manualInboxCollapsed ?? (sessionInfoOpen || sessionTabCollapsesInbox)
  const toggleInbox = useCallback(() => {
    setManualInboxCollapsed(
      (manual) => !(manual ?? (sessionInfoOpen || sessionTabCollapsesInbox)),
    )
  }, [sessionTabCollapsesInbox, sessionInfoOpen])

  return {
    activeSessionView,
    setActiveSessionView,
    sessionTabRequest,
    setSessionTabRequest,
    inboxCollapsed,
    toggleInbox,
  }
}
