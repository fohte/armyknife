import type { Dispatch, SetStateAction } from 'react'
import { useCallback } from 'react'

import type { useSessionHistory } from '#session-history'
import type { useSavedInboxViews } from '#use-saved-inbox-views'

export function useAppNavigationActions({
  isMobile,
  navigate,
  savedViews,
  setCommandPaletteOpen,
  setInboxFilterQuery,
  setMobileNavOpen,
  openSessionInInbox,
  openMessageInInbox,
}: {
  setCommandPaletteOpen: Dispatch<SetStateAction<boolean>>
  isMobile: boolean
  navigate: ReturnType<typeof useSessionHistory>['navigate']
  savedViews: ReturnType<typeof useSavedInboxViews>
  setInboxFilterQuery: Dispatch<SetStateAction<string>>
  setMobileNavOpen: Dispatch<SetStateAction<boolean>>
  openSessionInInbox: (id: string) => void
  openMessageInInbox: (sessionId: string, messageId: string) => void
}) {
  const closeMobileNav = useCallback(() => {
    setMobileNavOpen(false)
  }, [])

  const openMobilePalette = useCallback(() => {
    closeMobileNav()
    setCommandPaletteOpen(true)
  }, [closeMobileNav, setCommandPaletteOpen])

  const openSessionFromNavigation = useCallback(
    (id: string) => {
      closeMobileNav()
      openSessionInInbox(id)
    },
    [closeMobileNav, openSessionInInbox],
  )

  const openMessageFromNavigation = useCallback(
    (sessionId: string, messageId: string) => {
      closeMobileNav()
      openMessageInInbox(sessionId, messageId)
    },
    [closeMobileNav, openMessageInInbox],
  )

  const selectInboxSavedView = useCallback(
    (id: string) => {
      const query = savedViews.selectView(id)
      if (query === null) return
      setInboxFilterQuery(query)
      navigate((current) => ({
        ...current,
        view: 'inbox',
        conversationOpen: isMobile ? false : current.conversationOpen,
      }))
    },
    [isMobile, navigate, savedViews.selectView, setInboxFilterQuery],
  )

  const selectSavedViewFromNavigation = useCallback(
    (id: string) => {
      closeMobileNav()
      selectInboxSavedView(id)
    },
    [closeMobileNav, selectInboxSavedView],
  )

  return {
    closeMobileNav,
    openMobilePalette,
    openSessionFromNavigation,
    openMessageFromNavigation,
    selectInboxSavedView,
    selectSavedViewFromNavigation,
  }
}
