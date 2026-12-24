import { useCallback, useEffect, useRef, useState } from 'react'

import type { SessionView } from '#session-navigation'

export type SessionHistoryState = {
  selectedId: string | null
  messageId: string | null
  view: SessionView
  conversationOpen: boolean
  // Whether a phone shows one Inbox item as its own screen.
  itemOpen: boolean
  newSessionMode: 'form' | 'palette' | null
}

export type HistoryMode = 'push' | 'replace'

const sessionHistoryKey = 'agentWatchSessionHistory'

type StateUpdate =
  SessionHistoryState | ((current: SessionHistoryState) => SessionHistoryState)

// Whether the Inbox view gives the whole width to something else on a desktop.
export function isInboxListHidden({
  conversationOpen,
  newSessionMode,
}: Pick<SessionHistoryState, 'conversationOpen' | 'newSessionMode'>) {
  return conversationOpen || newSessionMode === 'form'
}

// Leaves a full-width conversation or new session form for the view itself.
export function switchView(
  current: SessionHistoryState,
  view: SessionView,
): SessionHistoryState {
  return {
    ...current,
    view,
    messageId: null,
    conversationOpen: false,
    itemOpen: false,
    newSessionMode: null,
  }
}

// An item screen needs a session, and gives way to every other screen.
function withoutStaleItem(state: SessionHistoryState): SessionHistoryState {
  return state.itemOpen &&
    (state.selectedId === null ||
      state.view === 'board' ||
      state.conversationOpen ||
      state.newSessionMode === 'form')
    ? { ...state, itemOpen: false }
    : state
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
}

function asRecord(value: unknown): Record<string, unknown> | null {
  return isRecord(value) ? value : null
}

function isSessionHistoryState(value: unknown): value is SessionHistoryState {
  const record = asRecord(value)
  return (
    record !== null &&
    (typeof record['selectedId'] === 'string' ||
      record['selectedId'] === null) &&
    (record['messageId'] === undefined ||
      record['messageId'] === null ||
      typeof record['messageId'] === 'string') &&
    (record['view'] === 'inbox' || record['view'] === 'board') &&
    typeof record['conversationOpen'] === 'boolean' &&
    (record['itemOpen'] === undefined ||
      typeof record['itemOpen'] === 'boolean') &&
    (record['newSessionMode'] === undefined ||
      record['newSessionMode'] === null ||
      record['newSessionMode'] === 'form' ||
      record['newSessionMode'] === 'palette')
  )
}

function readPreviousNavigation(value: unknown): SessionHistoryState | null {
  const historyState = asRecord(value)
  const entry = asRecord(historyState?.[sessionHistoryKey])
  const previousNavigation = entry?.['previousNavigation']
  if (!isSessionHistoryState(previousNavigation)) return null
  return {
    ...previousNavigation,
    messageId: previousNavigation.messageId ?? null,
    newSessionMode: previousNavigation.newSessionMode ?? null,
  }
}

function readSessionHistoryState(url: URL): SessionHistoryState {
  const view = url.searchParams.get('view')
  const newSession = url.searchParams.get('newSession')
  const messageId = url.searchParams.get('message')
  return withoutStaleItem({
    selectedId: url.searchParams.get('session'),
    messageId,
    view: view === 'board' ? 'board' : 'inbox',
    conversationOpen:
      url.searchParams.get('screen') === 'conversation' || messageId !== null,
    itemOpen: url.searchParams.get('screen') === 'item',
    newSessionMode:
      newSession === 'form' || newSession === 'palette' ? newSession : null,
  })
}

function sessionHistoryUrl(state: SessionHistoryState, currentUrl: URL): URL {
  const url = new URL(currentUrl)
  url.searchParams.delete('session')
  url.searchParams.delete('message')
  url.searchParams.delete('view')
  url.searchParams.delete('screen')
  url.searchParams.delete('newSession')
  if (state.selectedId !== null) {
    url.searchParams.set('session', state.selectedId)
  }
  if (state.messageId !== null) {
    url.searchParams.set('message', state.messageId)
  }
  if (state.view === 'board') {
    url.searchParams.set('view', 'board')
  }
  if (state.conversationOpen) {
    url.searchParams.set('screen', 'conversation')
  }
  if (state.itemOpen) {
    url.searchParams.set('screen', 'item')
  }
  if (state.newSessionMode !== null) {
    url.searchParams.set('newSession', state.newSessionMode)
  }
  return url
}

function writeSessionHistory(
  state: SessionHistoryState,
  mode: HistoryMode,
  previousNavigation: SessionHistoryState,
) {
  const url = sessionHistoryUrl(state, new URL(window.location.href))
  const existingState = asRecord(window.history.state)
  const nextHistoryState = existingState === null ? {} : { ...existingState }
  nextHistoryState[sessionHistoryKey] = {
    previousNavigation:
      mode === 'push'
        ? previousNavigation
        : readPreviousNavigation(window.history.state),
  }
  if (mode === 'push') {
    window.history.pushState(nextHistoryState, '', url)
  } else {
    window.history.replaceState(nextHistoryState, '', url)
  }
}

export function useSessionHistory() {
  const stateRef = useRef(
    readSessionHistoryState(new URL(window.location.href)),
  )
  const [state, setState] = useState(stateRef.current)
  const linkedMessageRequestIdRef = useRef(0)
  const [linkedMessageRequestId, setLinkedMessageRequestId] = useState(0)
  const recordLinkedMessageRequest = useCallback(() => {
    const nextRequestId = linkedMessageRequestIdRef.current + 1
    linkedMessageRequestIdRef.current = nextRequestId
    setLinkedMessageRequestId(nextRequestId)
  }, [])

  useEffect(() => {
    const onPopState = () => {
      const nextState = readSessionHistoryState(new URL(window.location.href))
      if (nextState.messageId !== null) recordLinkedMessageRequest()
      stateRef.current = nextState
      setState(nextState)
    }
    window.addEventListener('popstate', onPopState)
    return () => {
      window.removeEventListener('popstate', onPopState)
    }
  }, [recordLinkedMessageRequest])

  const navigate = useCallback(
    (update: StateUpdate, mode: HistoryMode = 'push') => {
      const currentState = stateRef.current
      const requestedState =
        typeof update === 'function' ? update(stateRef.current) : update
      const nextState = withoutStaleItem(
        requestedState.selectedId !== currentState.selectedId
          ? { ...requestedState, messageId: null }
          : requestedState,
      )
      if (
        nextState.messageId !== null &&
        nextState.messageId === currentState.messageId
      ) {
        recordLinkedMessageRequest()
      }
      const previousState = currentState
      stateRef.current = nextState
      writeSessionHistory(nextState, mode, previousState)
      setState(nextState)
    },
    [recordLinkedMessageRequest],
  )
  const navigateToMessage = useCallback(
    (sessionId: string, messageId: string) => {
      const previousState = stateRef.current
      const nextState: SessionHistoryState = {
        ...previousState,
        selectedId: sessionId,
        messageId,
        view: 'inbox',
        conversationOpen: true,
        itemOpen: false,
        newSessionMode: null,
      }
      stateRef.current = nextState
      writeSessionHistory(nextState, 'push', previousState)
      recordLinkedMessageRequest()
      setState(nextState)
    },
    [recordLinkedMessageRequest],
  )
  const clearLinkedMessage = useCallback(() => {
    navigate((current) => ({ ...current, messageId: null }), 'replace')
  }, [navigate])

  const backToInbox = useCallback(() => {
    const currentState = stateRef.current
    const previousNavigation = readPreviousNavigation(window.history.state)
    // A conversation opened from an item goes back to it, whichever session
    // the conversation is of.
    if (
      previousNavigation?.itemOpen === true ||
      (currentState.selectedId !== null &&
        currentState.view === 'inbox' &&
        previousNavigation?.selectedId === currentState.selectedId &&
        previousNavigation.view === 'inbox' &&
        previousNavigation.messageId === null &&
        !previousNavigation.conversationOpen)
    ) {
      window.history.back()
      return
    }
    navigate(
      (current) => ({
        ...current,
        messageId: null,
        conversationOpen: false,
      }),
      'replace',
    )
  }, [navigate])

  const backFromItem = useCallback(() => {
    const previousNavigation = readPreviousNavigation(window.history.state)
    if (
      previousNavigation?.view === 'inbox' &&
      !previousNavigation.conversationOpen &&
      !previousNavigation.itemOpen &&
      previousNavigation.newSessionMode === null
    ) {
      window.history.back()
      return
    }
    navigate((current) => ({ ...current, itemOpen: false }), 'replace')
  }, [navigate])

  const backFromNewSession = useCallback(() => {
    const previousNavigation = readPreviousNavigation(window.history.state)
    if (
      stateRef.current.newSessionMode !== null &&
      previousNavigation?.newSessionMode === null
    ) {
      window.history.back()
      return
    }
    navigate((current) => ({ ...current, newSessionMode: null }), 'replace')
  }, [navigate])

  return {
    ...state,
    linkedMessageRequestId,
    backFromItem,
    backFromNewSession,
    backToInbox,
    clearLinkedMessage,
    navigate,
    navigateToMessage,
  }
}
