import { useCallback, useRef } from 'react'

type SessionSelection = {
  newSessionMode: 'form' | 'palette' | null
  switchFromNewSessionToSession: (id: string, openConversation: boolean) => void
  openConversation: (id: string) => void
}

export function useAppWorkspaceSessionCallbacks({
  newSessionMode,
  switchFromNewSessionToSession,
  openConversation,
}: SessionSelection) {
  const selectRef = useRef<(id: string) => void>(() => undefined)
  selectRef.current = (id) => {
    if (newSessionMode === 'form') {
      switchFromNewSessionToSession(id, true)
      return
    }
    openConversation(id)
  }
  return useCallback((id: string) => {
    selectRef.current(id)
  }, [])
}
