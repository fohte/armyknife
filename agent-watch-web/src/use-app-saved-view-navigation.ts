import type { Dispatch, SetStateAction } from 'react'
import { useCallback } from 'react'

import type { useSessionHistory } from '#session-history'
import type { useSavedInboxViews } from '#use-saved-inbox-views'

export function useAppSavedViewNavigation({
  closeMobileNav,
  isMobile,
  navigate,
  savedViews,
  setInboxFilterQuery,
}: {
  closeMobileNav: () => void
  isMobile: boolean
  navigate: ReturnType<typeof useSessionHistory>['navigate']
  savedViews: ReturnType<typeof useSavedInboxViews>
  setInboxFilterQuery: Dispatch<SetStateAction<string>>
}) {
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

  return { selectInboxSavedView, selectSavedViewFromNavigation }
}
