import { useCallback, useEffect, useRef } from 'react'

import type { SessionTabReference } from '#components/session-view-tabs'

type UseConversationSessionTabsOptions<TWebUi> = {
  sessionId: string
  sessionTabs: readonly { id: string }[]
  selectedSessionTabId: string
  selectSessionTab: (id: string) => void
  isWebUiFullScreen?: boolean
  isMobile: boolean
  sessionInfoOpen: boolean
  onCloseSessionInfo: () => void
  sessionTabRequest: SessionTabReference | null
  onSessionTabRequestHandled?: () => void
  onSessionViewChange?: (sessionId: string, tabId: string) => void
  onOpenCrit: () => void
  onOpenWebUi: (webUi: TWebUi, url: string) => void
}

export function useConversationSessionTabs<TWebUi>({
  sessionId,
  sessionTabs,
  selectedSessionTabId,
  selectSessionTab,
  isWebUiFullScreen = false,
  isMobile,
  sessionInfoOpen,
  onCloseSessionInfo,
  sessionTabRequest,
  onSessionTabRequestHandled,
  onSessionViewChange,
  onOpenCrit,
  onOpenWebUi,
}: UseConversationSessionTabsOptions<TWebUi>) {
  const lastReportedSessionView = useRef<SessionTabReference | null>(null)
  const openSessionView = useCallback(
    (id: string) => {
      selectSessionTab(id)
      if (isMobile && sessionInfoOpen) onCloseSessionInfo()
    },
    [isMobile, onCloseSessionInfo, selectSessionTab, sessionInfoOpen],
  )
  const openCrit = useCallback(() => {
    onOpenCrit()
    if (isMobile && sessionInfoOpen) onCloseSessionInfo()
  }, [isMobile, onCloseSessionInfo, onOpenCrit, sessionInfoOpen])
  const openWebUi = useCallback(
    (webUi: TWebUi, url: string) => {
      onOpenWebUi(webUi, url)
      if (isMobile && sessionInfoOpen) onCloseSessionInfo()
    },
    [isMobile, onCloseSessionInfo, onOpenWebUi, sessionInfoOpen],
  )

  useEffect(() => {
    if (onSessionViewChange === undefined) return
    const previousView = lastReportedSessionView.current
    if (
      previousView?.sessionId === sessionId &&
      previousView.tabId === selectedSessionTabId
    ) {
      return
    }

    const nextView = { sessionId, tabId: selectedSessionTabId }
    lastReportedSessionView.current = nextView
    onSessionViewChange(sessionId, selectedSessionTabId)
  }, [onSessionViewChange, selectedSessionTabId, sessionId])

  useEffect(() => {
    if (
      sessionTabRequest?.sessionId !== sessionId ||
      !sessionTabs.some(({ id }) => id === sessionTabRequest.tabId)
    ) {
      return
    }
    openSessionView(sessionTabRequest.tabId)
    onSessionTabRequestHandled?.()
  }, [
    onSessionTabRequestHandled,
    openSessionView,
    sessionId,
    sessionTabRequest,
    sessionTabs,
  ])

  useEffect(() => {
    if (isMobile || isWebUiFullScreen) return
    const onKeyDown = (event: KeyboardEvent) => {
      if (sessionTabs.length < 2) return
      // Some browsers clear isComposing before dispatching the IME confirmation key.
      const isLegacyImeKey = Reflect.get(event, 'keyCode') === 229
      if (
        !event.altKey ||
        event.ctrlKey ||
        event.metaKey ||
        event.shiftKey ||
        event.isComposing ||
        isLegacyImeKey ||
        document.querySelector('[aria-modal="true"]') !== null
      ) {
        return
      }
      const match = /^(?:Digit|Numpad)([1-9])$/.exec(event.code)
      if (match === null) return
      const tab = sessionTabs[Number(match[1]) - 1]
      if (tab === undefined) return
      event.preventDefault()
      openSessionView(tab.id)
    }
    window.addEventListener('keydown', onKeyDown)
    return () => {
      window.removeEventListener('keydown', onKeyDown)
    }
  }, [isMobile, isWebUiFullScreen, openSessionView, sessionTabs])

  return { openSessionView, openCrit, openWebUi }
}
