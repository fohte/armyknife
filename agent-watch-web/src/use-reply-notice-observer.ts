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
  snapshotRevision: number
  sessions: readonly Session[]
  shownSession: Session | undefined
  openSession: (sessionId: string) => void
  setSessionTabRequest: (request: SessionTabReference) => void
}

export function useReplyNoticeObserver({
  loaded,
  snapshotRevision,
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
  const snapshotRevisionRef = useRef(snapshotRevision)
  snapshotRevisionRef.current = snapshotRevision
  const processedSnapshotRevision = useRef<number | null>(null)
  const hasBaseline = useRef(false)
  const resumeBaselineAfterRevision = useRef<number | null>(null)

  useEffect(
    () =>
      subscribeToPageVisibility(
        typeof document === 'undefined' ? undefined : document,
        (visible) => {
          if (visible) {
            resumeBaselineAfterRevision.current = snapshotRevisionRef.current
          }
        },
      ),
    [],
  )

  useEffect(() => {
    if (!loaded || reconcile === undefined || notify === undefined) return

    const isNewSnapshot = processedSnapshotRevision.current !== snapshotRevision
    const isResumeSnapshot =
      resumeBaselineAfterRevision.current !== null &&
      snapshotRevision > resumeBaselineAfterRevision.current
    const observation = observeReplyNotices(
      previous.current,
      sessions,
      shownSession?.id ?? null,
      !hasBaseline.current || !isNewSnapshot || isResumeSnapshot,
    )
    if (isNewSnapshot) {
      processedSnapshotRevision.current = snapshotRevision
      previous.current = observation.snapshot
      hasBaseline.current = true
      if (isResumeSnapshot) resumeBaselineAfterRevision.current = null
    }
    reconcile(observation.activeReplyIds)
    notify(observation.newNotices)
  }, [loaded, sessions, snapshotRevision, shownSession?.id, reconcile, notify])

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
