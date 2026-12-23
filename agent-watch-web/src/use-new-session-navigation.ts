import { useCallback } from 'react'

import type { HistoryMode, SessionHistoryState } from '#session-history'

type NewSessionMode = 'form' | 'palette'

type NewSessionNavigationOptions = {
  backFromNewSession: () => void
  closeMobileNav: () => void
  navigate: (
    update: (current: SessionHistoryState) => SessionHistoryState,
    mode?: HistoryMode,
  ) => void
  setCommandPaletteOpen: (isOpen: boolean) => void
  handOffSessionLaunch: () => boolean
}

export function useNewSessionNavigation({
  backFromNewSession,
  closeMobileNav,
  navigate,
  setCommandPaletteOpen,
  handOffSessionLaunch,
}: NewSessionNavigationOptions) {
  const openNewSession = useCallback(
    (mode: NewSessionMode) => {
      handOffSessionLaunch()
      setCommandPaletteOpen(false)
      closeMobileNav()
      navigate((current) => ({
        ...current,
        ...(mode === 'form'
          ? {
              view: 'inbox' as const,
              selectedId: null,
              conversationOpen: false,
            }
          : {}),
        newSessionMode: mode,
      }))
    },
    [closeMobileNav, handOffSessionLaunch, navigate, setCommandPaletteOpen],
  )
  const closeNewSession = useCallback(() => {
    handOffSessionLaunch()
    backFromNewSession()
  }, [backFromNewSession, handOffSessionLaunch])

  return { closeNewSession, openNewSession }
}
