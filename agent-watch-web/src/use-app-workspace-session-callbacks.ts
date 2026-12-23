import { useCallback, useRef } from 'react'

type SessionSelection = {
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
}: SessionSelection) {
  const selectRef = useRef<(id: string, groupId: string | null) => void>(
    () => undefined,
  )
  selectRef.current = (id, groupId) => {
    setSelectedInboxRow({ sessionId: id, groupId })
    // A phone shows one screen at a time; a desktop keeps the list beside the
    // conversation.
    if (isMobile) openConversation(id)
    else selectSession(id)
  }
  return useCallback((id: string, groupId: string | null = null) => {
    selectRef.current(id, groupId)
  }, [])
}
