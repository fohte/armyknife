import type { ReactNode } from 'react'
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
} from 'react'

import {
  type ActiveReplyNoticeIds,
  dismissAllReplyToasts,
  dismissReplyToast,
  emptyReplyToastState,
  reconcileReplyToasts,
  REPLY_TOAST_AUTO_DISMISS_MS,
  type ReplyNotice,
  type ReplyToastState,
  upsertReplyToast,
} from '#reply-notices'

type ReplyNoticeOpenHandler = (notice: ReplyNotice) => void

type ReplyNoticeToastsContextValue = {
  state: ReplyToastState
  notify: (notices: readonly ReplyNotice[]) => void
  reconcile: (activeReplyIds: ActiveReplyNoticeIds) => void
  dismiss: (sessionId: string) => void
  dismissAll: () => void
  open: (notice: ReplyNotice) => void
  registerOpenHandler: (handler: ReplyNoticeOpenHandler | null) => void
}

const ReplyNoticeToastsContext =
  createContext<ReplyNoticeToastsContextValue | null>(null)

export function ReplyNoticeToastsProvider({
  children,
}: {
  children: ReactNode
}) {
  const [state, setState] = useState<ReplyToastState>(emptyReplyToastState)
  const stateRef = useRef(state)
  const timers = useRef(new Map<string, ReturnType<typeof setTimeout>>())
  const groupTimer = useRef<ReturnType<typeof setTimeout> | null>(null)
  const openHandler = useRef<ReplyNoticeOpenHandler | null>(null)

  const updateState = useCallback(
    (update: (current: ReplyToastState) => ReplyToastState) => {
      const next = update(stateRef.current)
      stateRef.current = next
      setState(next)
      return next
    },
    [],
  )

  const clearSessionTimer = useCallback((sessionId: string) => {
    const timer = timers.current.get(sessionId)
    if (timer !== undefined) clearTimeout(timer)
    timers.current.delete(sessionId)
  }, [])

  const clearAllSessionTimers = useCallback(() => {
    for (const timer of timers.current.values()) clearTimeout(timer)
    timers.current.clear()
  }, [])

  const clearGroupTimer = useCallback(() => {
    if (groupTimer.current !== null) clearTimeout(groupTimer.current)
    groupTimer.current = null
  }, [])

  const dismiss = useCallback(
    (sessionId: string) => {
      clearSessionTimer(sessionId)
      const next = updateState((current) =>
        dismissReplyToast(current, sessionId),
      )
      if (next.entries.length === 0) clearGroupTimer()
    },
    [clearGroupTimer, clearSessionTimer, updateState],
  )

  const dismissAll = useCallback(() => {
    clearAllSessionTimers()
    clearGroupTimer()
    updateState(dismissAllReplyToasts)
  }, [clearAllSessionTimers, clearGroupTimer, updateState])

  const scheduleSessionTimer = useCallback(
    (sessionId: string) => {
      clearSessionTimer(sessionId)
      const handle = setTimeout(() => {
        if (timers.current.get(sessionId) !== handle) return
        timers.current.delete(sessionId)
        updateState((current) => dismissReplyToast(current, sessionId))
      }, REPLY_TOAST_AUTO_DISMISS_MS)
      timers.current.set(sessionId, handle)
    },
    [clearSessionTimer, updateState],
  )

  const scheduleGroupTimer = useCallback(() => {
    clearGroupTimer()
    clearAllSessionTimers()
    const handle = setTimeout(() => {
      if (groupTimer.current !== handle) return
      groupTimer.current = null
      updateState(() => emptyReplyToastState)
    }, REPLY_TOAST_AUTO_DISMISS_MS)
    groupTimer.current = handle
  }, [clearAllSessionTimers, clearGroupTimer, updateState])

  const notify = useCallback(
    (notices: readonly ReplyNotice[]) => {
      if (notices.length === 0) return
      const next = updateState((current) =>
        notices.reduce(
          (updated, notice) => upsertReplyToast(updated, notice),
          current,
        ),
      )
      if (next.grouped) {
        scheduleGroupTimer()
        return
      }
      for (const notice of notices) scheduleSessionTimer(notice.sessionId)
    },
    [scheduleGroupTimer, scheduleSessionTimer, updateState],
  )

  const reconcile = useCallback(
    (activeReplyIds: ActiveReplyNoticeIds) => {
      const next = updateState((current) =>
        reconcileReplyToasts(current, activeReplyIds),
      )
      if (next.entries.length === 0) clearGroupTimer()
    },
    [clearGroupTimer, updateState],
  )

  const open = useCallback(
    (notice: ReplyNotice) => {
      dismiss(notice.sessionId)
      openHandler.current?.(notice)
    },
    [dismiss],
  )

  const registerOpenHandler = useCallback(
    (handler: ReplyNoticeOpenHandler | null) => {
      openHandler.current = handler
    },
    [],
  )

  useEffect(
    () => () => {
      clearAllSessionTimers()
      clearGroupTimer()
    },
    [clearAllSessionTimers, clearGroupTimer],
  )

  useEffect(() => {
    const visibleSessionIds = new Set(
      state.entries.map(({ notice }) => notice.sessionId),
    )
    for (const sessionId of timers.current.keys()) {
      if (visibleSessionIds.has(sessionId)) continue
      clearSessionTimer(sessionId)
    }
  }, [clearSessionTimer, state.entries])

  const value = useMemo(
    () => ({
      state,
      notify,
      reconcile,
      dismiss,
      dismissAll,
      open,
      registerOpenHandler,
    }),
    [state, notify, reconcile, dismiss, dismissAll, open, registerOpenHandler],
  )

  return (
    <ReplyNoticeToastsContext.Provider value={value}>
      {children}
    </ReplyNoticeToastsContext.Provider>
  )
}

export function useReplyNoticeToasts() {
  return useContext(ReplyNoticeToastsContext)
}
