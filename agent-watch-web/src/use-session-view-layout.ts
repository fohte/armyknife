import { useCallback, useState } from 'react'

import type { SessionTabReference } from '#components/session-view-tabs'

type UseSessionViewLayoutOptions = {
  selectedSessionId: string | null
}

export function useSessionViewLayout({
  selectedSessionId,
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
  const inboxCollapsed = manualInboxCollapsed ?? sessionTabCollapsesInbox
  const toggleInbox = useCallback(() => {
    setManualInboxCollapsed((manual) => !(manual ?? sessionTabCollapsesInbox))
  }, [sessionTabCollapsesInbox])

  return {
    activeSessionView,
    setActiveSessionView,
    sessionTabRequest,
    setSessionTabRequest,
    inboxCollapsed,
    toggleInbox,
  }
}
