import { useCallback, useRef } from 'react'

import type { useSessionHistory } from '#session-history'

type SessionSelection = {
  isItemRow: (groupId: string) => boolean
  navigate: ReturnType<typeof useSessionHistory>['navigate']
  isMobile: boolean
  setSelectedInboxRow: (row: {
    sessionId: string
    groupId: string | null
  }) => void
  selectSession: (id: string) => void
  openConversation: (id: string) => void
}

export function useAppWorkspaceSessionCallbacks({
  isMobile,
  setSelectedInboxRow,
  selectSession,
  openConversation,
  isItemRow,
  navigate,
}: SessionSelection) {
  const selectRef = useRef<(id: string, groupId: string | null) => void>(
    () => undefined,
  )
  selectRef.current = (id, groupId) => {
    setSelectedInboxRow({ sessionId: id, groupId })
    // A phone shows one screen at a time; a desktop keeps the list beside the
    // conversation.
    if (!isMobile) selectSession(id)
    else if (groupId !== null && isItemRow(groupId)) {
      navigate((current) => ({
        ...current,
        selectedId: id,
        conversationOpen: false,
        itemOpen: true,
      }))
    } else openConversation(id)
  }
  return useCallback((id: string, groupId: string | null = null) => {
    selectRef.current(id, groupId)
  }, [])
}
