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
  expireReplyToasts,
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
  const timers = useRef(
    new Map<string, { handle: ReturnType<typeof setTimeout>; token: symbol }>(),
  )
  const openHandler = useRef<ReplyNoticeOpenHandler | null>(null)

  const dismiss = useCallback((sessionId: string) => {
    const timer = timers.current.get(sessionId)
    if (timer !== undefined) clearTimeout(timer.handle)
    timers.current.delete(sessionId)
    setState((current) => dismissReplyToast(current, sessionId))
  }, [])

  const dismissAll = useCallback(() => {
    for (const { handle } of timers.current.values()) clearTimeout(handle)
    timers.current.clear()
    setState(dismissAllReplyToasts)
  }, [])

  const notify = useCallback((notices: readonly ReplyNotice[]) => {
    if (notices.length === 0) return
    const now = Date.now()
    for (const notice of notices) {
      const sessionId = notice.sessionId
      const previous = timers.current.get(sessionId)
      if (previous !== undefined) clearTimeout(previous.handle)
      const token = Symbol(sessionId)
      const handle = setTimeout(() => {
        if (timers.current.get(sessionId)?.token !== token) return
        timers.current.delete(sessionId)
        setState((current) => expireReplyToasts(current, Date.now()))
      }, REPLY_TOAST_AUTO_DISMISS_MS)
      timers.current.set(sessionId, { handle, token })
    }
    setState((current) =>
      notices.reduce(
        (next, notice) => upsertReplyToast(next, notice, now),
        current,
      ),
    )
  }, [])

  const reconcile = useCallback((activeReplyIds: ActiveReplyNoticeIds) => {
    setState((current) => reconcileReplyToasts(current, activeReplyIds))
  }, [])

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
      for (const { handle } of timers.current.values()) clearTimeout(handle)
      timers.current.clear()
    },
    [],
  )

  useEffect(() => {
    const visibleSessionIds = new Set(
      state.entries.map(({ notice }) => notice.sessionId),
    )
    for (const [sessionId, timer] of timers.current) {
      if (visibleSessionIds.has(sessionId)) continue
      clearTimeout(timer.handle)
      timers.current.delete(sessionId)
    }
  }, [state.entries])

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
