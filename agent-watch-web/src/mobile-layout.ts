import {
  type RefObject,
  useCallback,
  useEffect,
  useSyncExternalStore,
} from 'react'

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

export function isEditableElement(
  target: EventTarget | null,
): target is HTMLElement {
  return (
    target instanceof HTMLElement &&
    ((target instanceof HTMLInputElement &&
      !nonTextInputTypes.has(target.type)) ||
      target instanceof HTMLTextAreaElement ||
      target.isContentEditable)
  )
}

function subscribeToFocus(listener: () => void) {
  document.addEventListener('focusin', listener)
  document.addEventListener('focusout', listener)
  return () => {
    document.removeEventListener('focusin', listener)
    document.removeEventListener('focusout', listener)
  }
}

// Says what the focused text field is for. A focused field stands in for "the
// phone keyboard is up", which browsers do not report.
export function useFocusedTextField<T>(
  enabled: boolean,
  classify: (field: HTMLElement) => T | null,
): T | null {
  return useSyncExternalStore(
    subscribeToFocus,
    () => {
      const focused = document.activeElement
      if (!enabled || !isEditableElement(focused)) return null
      return classify(focused)
    },
    () => null,
  )
}

export function useFocusedTextFieldWithin(
  enabled: boolean,
  containerRef: RefObject<HTMLElement | null>,
): boolean {
  return (
    useFocusedTextField(enabled, (field) =>
      containerRef.current?.contains(field) === true ? true : null,
    ) === true
  )
}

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

  return { isMobile }
}
type MobileNavigationOptions = {
  isMobile: boolean
  conversationOpen: boolean
  itemOpen: boolean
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
  itemOpen,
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
    // A desktop needs this too: without it, the Inbox list would stay hidden.
    if (conversationOpen && !selectedSessionExists) {
      setConversationOpen(false)
    }
    // A desktop chooses what its Inbox shows by the items it lists.
    // An item screen moves on to the next item instead.
    if (
      isMobile &&
      !itemOpen &&
      !selectedSessionExists &&
      selectedId !== firstNavigableSessionId
    ) {
      setSelectedId(firstNavigableSessionId)
    }
  }, [
    conversationOpen,
    firstNavigableSessionId,
    isMobile,
    itemOpen,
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
