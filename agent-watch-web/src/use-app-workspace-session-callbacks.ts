import { useCallback, useRef } from 'react'

type SessionSelection = {
  newSessionMode: 'form' | 'palette' | null
  setSelectedInboxRow: (row: {
    sessionId: string
    groupId: string | null
  }) => void
  switchFromNewSessionToSession: (id: string, openConversation: boolean) => void
  openConversation: (id: string) => void
}

export function useAppWorkspaceSessionCallbacks({
  newSessionMode,
  setSelectedInboxRow,
  switchFromNewSessionToSession,
  openConversation,
}: SessionSelection) {
  const selectRef = useRef<(id: string, groupId: string | null) => void>(
    () => undefined,
  )
  selectRef.current = (id, groupId) => {
    setSelectedInboxRow({ sessionId: id, groupId })
    if (newSessionMode === 'form') {
      switchFromNewSessionToSession(id, true)
      return
    }
    openConversation(id)
  }
  return useCallback((id: string, groupId: string | null = null) => {
    selectRef.current(id, groupId)
  }, [])
}
