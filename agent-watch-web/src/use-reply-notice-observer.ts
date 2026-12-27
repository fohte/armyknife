import { useCallback, useEffect, useRef } from 'react'

import type { SessionTabReference } from '#components/session-view-tabs'
import { replyNoticeTabRequest } from '#reply-notice-navigation'
import { useReplyNoticeToasts } from '#reply-notice-toasts'
import {
  observeReplyNotices,
  type ReplyNotice,
  type ReplyNoticeSnapshot,
} from '#reply-notices'
import { subscribeToPageVisibility } from '#session-visibility'
import type { Session } from '#types'

type UseReplyNoticeObserverOptions = {
  loaded: boolean
  sessions: readonly Session[]
  shownSession: Session | undefined
  openSession: (sessionId: string) => void
  setSessionTabRequest: (request: SessionTabReference) => void
}

export function useReplyNoticeObserver({
  loaded,
  sessions,
  shownSession,
  openSession,
  setSessionTabRequest,
}: UseReplyNoticeObserverOptions) {
  const toasts = useReplyNoticeToasts()
  const reconcile = toasts?.reconcile
  const notify = toasts?.notify
  const registerOpenHandler = toasts?.registerOpenHandler
  const previous = useRef<ReplyNoticeSnapshot | null>(null)
  const suppressNextSnapshot = useRef(true)

  useEffect(
    () =>
      subscribeToPageVisibility(
        typeof document === 'undefined' ? undefined : document,
        () => {
          suppressNextSnapshot.current = true
        },
      ),
    [],
  )

  useEffect(() => {
    if (!loaded || reconcile === undefined || notify === undefined) return

    const observation = observeReplyNotices(
      previous.current,
      sessions,
      shownSession?.id ?? null,
      suppressNextSnapshot.current,
    )
    previous.current = observation.snapshot
    suppressNextSnapshot.current = false
    reconcile(observation.activeReplyIds)
    notify(observation.newNotices)
  }, [loaded, sessions, shownSession?.id, reconcile, notify])

  const openNotice = useCallback(
    (notice: ReplyNotice) => {
      const session = sessions.find(({ id }) => id === notice.sessionId)
      setSessionTabRequest(replyNoticeTabRequest(notice, session))
      openSession(notice.sessionId)
    },
    [openSession, sessions, setSessionTabRequest],
  )

  useEffect(() => {
    if (registerOpenHandler === undefined) return
    registerOpenHandler(openNotice)
    return () => {
      registerOpenHandler(null)
    }
  }, [openNotice, registerOpenHandler])
}
