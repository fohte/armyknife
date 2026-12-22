import { useEffect, useMemo, useRef, useState } from 'react'

import { isSessionId } from '#components/markdown-references'
import { useSessionMobileNavigation } from '#mobile-layout'
import { useReference } from '#reference-store'
import {
  createReferencedSessionStore,
  type ReferencedSessions,
} from '#referenced-sessions'
import type { useSessionHistory } from '#session-history'
import type { SessionNavigationRow } from '#session-navigation'
import type { Session } from '#types'
import { useAppInboxRowSelection } from '#use-app-inbox-row-selection'

// Which session the app shows: a listed one, or one looked up because the list
// does not have it.
export function useAppSelectedSession({
  sessions,
  selectedId,
  loaded,
  navigationRows,
  navigableSessions,
  isMobile,
  view,
  conversationOpen,
  navigate,
  selectSession,
}: {
  sessions: readonly Session[]
  selectedId: string | null
  loaded: boolean
  navigationRows: readonly SessionNavigationRow[]
  navigableSessions: readonly Session[]
  isMobile: boolean
  view: ReturnType<typeof useSessionHistory>['view']
  conversationOpen: boolean
  navigate: ReturnType<typeof useSessionHistory>['navigate']
  selectSession: (id: string) => void
}) {
  const [store] = useState(createReferencedSessionStore)
  const {
    selectedSession: listedSession,
    selectedGroupId,
    selectedVisibleGroupId,
    setSelectedInboxRow,
  } = useAppInboxRowSelection({ sessions, selectedId, navigationRows })

  // A session that leaves the list while it is shown was closed, and the
  // selection moves on instead of looking it up.
  const listedSelectionRef = useRef<string | null>(null)
  if (listedSession !== undefined) {
    listedSelectionRef.current = selectedId
  } else if (listedSelectionRef.current !== selectedId) {
    listedSelectionRef.current = null
  }
  const lookupId =
    loaded &&
    listedSession === undefined &&
    listedSelectionRef.current === null &&
    selectedId !== null &&
    isSessionId(selectedId) &&
    // The store drops listed IDs whatever their case, so a lookup of one would
    // never settle.
    !sessions.some(({ id }) => id.toLowerCase() === selectedId.toLowerCase())
      ? selectedId
      : null
  const lookup = useReference(store, lookupId)
  const isLookingUp =
    lookupId !== null && (lookup === undefined || lookup.status === 'loading')
  const selectedSession =
    listedSession ?? (lookup?.status === 'found' ? lookup.value : undefined)

  useEffect(() => {
    store.forget(sessions.map((session) => session.id))
  }, [sessions, store])
  useEffect(() => {
    if (lookupId !== null) store.request([lookupId])
  }, [lookupId, store])

  const { showConversation } = useSessionMobileNavigation({
    isMobile,
    conversationOpen,
    navigableSessions,
    selectedId,
    selectedSessionExists: selectedSession !== undefined,
    // The selection is not replaced while it is being looked up.
    sessionsLoaded: loaded && !isLookingUp,
    navigate,
  })

  // The Inbox has no row for a looked-up session or an ended one, so a phone
  // that loads such a URL opens the conversation itself.
  const urlSelectionRef = useRef(selectedId)
  const opensFromUrl =
    lookup?.status === 'found' || listedSession?.isEnded === true
  useEffect(() => {
    const urlSelection = urlSelectionRef.current
    if (urlSelection === null || !loaded || isLookingUp) return
    urlSelectionRef.current = null
    if (
      isMobile &&
      view === 'inbox' &&
      !conversationOpen &&
      urlSelection === selectedId &&
      opensFromUrl
    ) {
      navigate((current) => ({ ...current, conversationOpen: true }), 'replace')
    }
  }, [
    conversationOpen,
    isLookingUp,
    isMobile,
    loaded,
    navigate,
    opensFromUrl,
    selectedId,
    view,
  ])

  const latestRef = useRef({ sessions, selectSession })
  latestRef.current = { sessions, selectSession }
  const referencedSessions = useMemo<ReferencedSessions>(
    () => ({
      store,
      open: (sessionId) => {
        const listed = latestRef.current.sessions.find(
          (session) => session.id.toLowerCase() === sessionId.toLowerCase(),
        )
        if (listed !== undefined) {
          latestRef.current.selectSession(listed.id)
          return
        }
        // Moving elsewhere while the lookup runs withdraws the click.
        const clickedAt = window.location.href
        void store.load(sessionId).then((session) => {
          if (session !== null && window.location.href === clickedAt) {
            latestRef.current.selectSession(session.id)
          }
        })
      },
    }),
    [store],
  )

  return {
    selectedSession,
    selectedGroupId,
    selectedVisibleGroupId,
    setSelectedInboxRow,
    showMobileConversation: showConversation,
    referencedSessions,
  }
}
