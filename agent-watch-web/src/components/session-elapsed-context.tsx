import {
  createContext,
  type ReactNode,
  useCallback,
  useContext,
  useSyncExternalStore,
} from 'react'

const SessionElapsedStartedAtContext = createContext<number | null>(null)
const SessionElapsedStoreContext = createContext<SessionElapsedStore | null>(
  null,
)

export type SessionElapsedStore = {
  getStartedAt: (sessionId: string) => number | null
  setStartedAt: (sessionId: string, startedAt: number) => void
  remove: (sessionId: string) => void
  subscribe: (sessionId: string, listener: () => void) => () => void
}

export function createSessionElapsedStore(): SessionElapsedStore {
  const startedAtBySessionId = new Map<string, number>()
  const listenersBySessionId = new Map<string, Set<() => void>>()

  const notify = (sessionId: string) => {
    for (const listener of listenersBySessionId.get(sessionId) ?? []) {
      listener()
    }
  }

  return {
    getStartedAt: (sessionId) => startedAtBySessionId.get(sessionId) ?? null,
    setStartedAt: (sessionId, startedAt) => {
      if (startedAtBySessionId.get(sessionId) === startedAt) return
      startedAtBySessionId.set(sessionId, startedAt)
      notify(sessionId)
    },
    remove: (sessionId) => {
      if (!startedAtBySessionId.delete(sessionId)) return
      notify(sessionId)
    },
    subscribe: (sessionId, listener) => {
      const listeners = listenersBySessionId.get(sessionId) ?? new Set()
      listeners.add(listener)
      listenersBySessionId.set(sessionId, listeners)
      return () => {
        listeners.delete(listener)
        if (listeners.size === 0) listenersBySessionId.delete(sessionId)
      }
    },
  }
}

export function SessionElapsedStoreProvider({
  children,
  store,
}: {
  children: ReactNode
  store: SessionElapsedStore
}) {
  return (
    <SessionElapsedStoreContext.Provider value={store}>
      {children}
    </SessionElapsedStoreContext.Provider>
  )
}

export function useSessionElapsedStore() {
  return useContext(SessionElapsedStoreContext)
}

export const SessionElapsedStartedAtProvider =
  SessionElapsedStartedAtContext.Provider

const subscribeToNothing = () => () => undefined
const getNoStartedAt = () => null

export function useSessionElapsedStartedAt(sessionId?: string) {
  const fallbackStartedAt = useContext(SessionElapsedStartedAtContext)
  const store = useContext(SessionElapsedStoreContext)
  const subscribe = useCallback(
    (listener: () => void) =>
      store !== null && sessionId !== undefined
        ? store.subscribe(sessionId, listener)
        : subscribeToNothing(),
    [sessionId, store],
  )
  const getStartedAt = useCallback(
    () =>
      store !== null && sessionId !== undefined
        ? store.getStartedAt(sessionId)
        : getNoStartedAt(),
    [sessionId, store],
  )
  const sessionStartedAt = useSyncExternalStore(
    subscribe,
    getStartedAt,
    getNoStartedAt,
  )

  return fallbackStartedAt ?? sessionStartedAt
}
