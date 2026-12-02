import { useCallback, useEffect, useState, useSyncExternalStore } from 'react'

import type { HistoryMode, SessionHistoryState } from '#session-history'
import type { Session } from '#types'

const mobileBreakpoint = '(max-width: 760px)'
const nonTextInputTypes = new Set([
  'button',
  'checkbox',
  'color',
  'file',
  'hidden',
  'image',
  'radio',
  'range',
  'reset',
  'submit',
])

export function useMobileLayout() {
  const isMobile = useSyncExternalStore(
    (listener) => {
      const query = window.matchMedia(mobileBreakpoint)
      query.addEventListener('change', listener)
      return () => {
        query.removeEventListener('change', listener)
      }
    },
    () => window.matchMedia(mobileBreakpoint).matches,
    () => false,
  )
  const [inProgressExpanded, setInProgressExpanded] = useState(false)
  const [waitingExpanded, setWaitingExpanded] = useState(true)
  const [doneExpanded, setDoneExpanded] = useState(false)

  useEffect(() => {
    const root = document.documentElement
    if (isMobile) {
      root.dataset['mobileLayout'] = 'true'
    } else {
      delete root.dataset['mobileLayout']
    }

    const viewport = window.visualViewport
    if (!isMobile || viewport === null) {
      root.style.removeProperty('--mobile-viewport-top')
      document.documentElement.style.removeProperty('--mobile-viewport-height')
      return () => {
        delete root.dataset['mobileLayout']
      }
    }

    const updateViewport = () => {
      root.style.setProperty(
        '--mobile-viewport-top',
        `${String(viewport.offsetTop)}px`,
      )
      root.style.setProperty(
        '--mobile-viewport-height',
        `${String(viewport.height)}px`,
      )
    }
    const isEditableElement = (
      target: EventTarget | null,
    ): target is HTMLElement =>
      target instanceof HTMLElement &&
      ((target instanceof HTMLInputElement &&
        !nonTextInputTypes.has(target.type)) ||
        target instanceof HTMLTextAreaElement ||
        target.isContentEditable)
    let focusOutFrame: number | null = null
    const handleFocusOut = (event: FocusEvent) => {
      if (
        !isEditableElement(event.target) ||
        isEditableElement(event.relatedTarget)
      ) {
        return
      }

      if (focusOutFrame !== null) {
        window.cancelAnimationFrame(focusOutFrame)
      }
      focusOutFrame = window.requestAnimationFrame(() => {
        focusOutFrame = null
        window.scrollTo(0, 0)
        updateViewport()
      })
    }
    updateViewport()
    viewport.addEventListener('resize', updateViewport)
    viewport.addEventListener('scroll', updateViewport)
    window.addEventListener('scroll', updateViewport)
    document.addEventListener('focusout', handleFocusOut)
    return () => {
      viewport.removeEventListener('resize', updateViewport)
      viewport.removeEventListener('scroll', updateViewport)
      window.removeEventListener('scroll', updateViewport)
      document.removeEventListener('focusout', handleFocusOut)
      if (focusOutFrame !== null) {
        window.cancelAnimationFrame(focusOutFrame)
      }
      root.style.removeProperty('--mobile-viewport-top')
      root.style.removeProperty('--mobile-viewport-height')
      delete root.dataset['mobileLayout']
    }
  }, [isMobile])

  return {
    isMobile,
    inProgressExpanded,
    setInProgressExpanded,
    waitingExpanded,
    setWaitingExpanded,
    doneExpanded,
    setDoneExpanded,
  }
}
type MobileNavigationOptions = {
  isMobile: boolean
  conversationOpen: boolean
  navigableSessions: readonly Session[]
  selectedId: string | null
  selectedSessionExists: boolean
  sessionsLoaded: boolean
  setSelectedId: (id: string | null) => void
  setConversationOpen: (open: boolean) => void
}

function useMobileNavigation({
  isMobile,
  conversationOpen,
  navigableSessions,
  selectedId,
  selectedSessionExists,
  sessionsLoaded,
  setSelectedId,
  setConversationOpen,
}: MobileNavigationOptions) {
  const firstNavigableSessionId = navigableSessions[0]?.id ?? null

  useEffect(() => {
    if (!sessionsLoaded) {
      return
    }
    if (isMobile && conversationOpen && !selectedSessionExists) {
      setConversationOpen(false)
    }
    if (!selectedSessionExists && selectedId !== firstNavigableSessionId) {
      setSelectedId(firstNavigableSessionId)
    }
  }, [
    conversationOpen,
    firstNavigableSessionId,
    isMobile,
    selectedId,
    sessionsLoaded,
    selectedSessionExists,
    setConversationOpen,
    setSelectedId,
  ])

  return {
    showConversation: isMobile && conversationOpen && selectedSessionExists,
  }
}

type SessionMobileNavigationOptions = Omit<
  MobileNavigationOptions,
  'setSelectedId' | 'setConversationOpen'
> & {
  navigate: (
    update: (current: SessionHistoryState) => SessionHistoryState,
    mode?: HistoryMode,
  ) => void
}

export function useSessionMobileNavigation({
  navigate,
  ...options
}: SessionMobileNavigationOptions) {
  const setSelectedId = useCallback(
    (id: string | null) => {
      navigate((current) => ({ ...current, selectedId: id }), 'replace')
    },
    [navigate],
  )
  const setConversationOpen = useCallback(
    (open: boolean) => {
      navigate((current) => ({ ...current, conversationOpen: open }), 'replace')
    },
    [navigate],
  )

  return useMobileNavigation({
    ...options,
    selectedSessionExists: options.selectedSessionExists,
    setSelectedId,
    setConversationOpen,
  })
}
