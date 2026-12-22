import { createContext, useSyncExternalStore } from 'react'

import { isSession } from '#session-feed'
import { requestPostJson } from '#session-operation-http'
import type { Session } from '#types'

// What is known about a session the list does not show.
export type ReferencedSession =
  | { status: 'loading' }
  | { status: 'found'; session: Session }
  | { status: 'missing' }
  | { status: 'failed' }

export type ReferencedSessionStore = ReturnType<
  typeof createReferencedSessionStore
>

export type ReferencedSessions = {
  store: ReferencedSessionStore
  // Opens the conversation of a referenced session, looking it up first if needed.
  open: (sessionId: string) => void
}

// Null outside the app, where only listed sessions are linked.
export const ReferencedSessionsContext =
  createContext<ReferencedSessions | null>(null)

function isReferencesResponse(
  value: unknown,
): value is { sessions: Session[] } {
  return (
    typeof value === 'object' &&
    value !== null &&
    'sessions' in value &&
    Array.isArray(value.sessions) &&
    value.sessions.every(isSession)
  )
}

export function createReferencedSessionStore() {
  // shortcut: a found session stays cached until the list shows it or the page
  // reloads, so renaming a closed session is not reflected until then.
  const entries = new Map<string, ReferencedSession>()
  const listeners = new Set<() => void>()
  let linkableIds: ReadonlySet<string> = new Set()
  let batch: string[] = []

  const publish = () => {
    const next = Array.from(entries).flatMap(([id, { status }]) =>
      status === 'missing' ? [] : [id],
    )
    if (
      next.length !== linkableIds.size ||
      next.some((id) => !linkableIds.has(id))
    ) {
      linkableIds = new Set(next)
    }
    for (const listener of listeners) listener()
  }

  const settle = (
    ids: readonly string[],
    found: ReadonlyMap<string, Session> | null,
  ) => {
    for (const id of ids) {
      // A session that has appeared in the list meanwhile has been forgotten.
      if (entries.get(id)?.status !== 'loading') continue
      const session = found?.get(id)
      entries.set(
        id,
        session !== undefined
          ? {
              status: 'found',
              // The tree leaves out ended sessions, so theirs cannot be shown.
              session:
                session.isEnded === true
                  ? { ...session, hasSessionTree: false }
                  : session,
            }
          : { status: found === null ? 'failed' : 'missing' },
      )
    }
    publish()
  }

  const lookUp = () => {
    const ids = batch
    batch = []
    void requestPostJson('/api/references', isReferencesResponse, {
      payload: { sessions: ids },
    }).match(
      ({ sessions }) => {
        settle(
          ids,
          new Map(
            sessions.map((session) => [session.id.toLowerCase(), session]),
          ),
        )
      },
      () => {
        settle(ids, null)
      },
    )
  }

  // IDs asked for in the same task go in one request.
  const enqueue = (ids: readonly string[]) => {
    if (ids.length === 0) return
    if (batch.length === 0) queueMicrotask(lookUp)
    for (const id of ids) {
      entries.set(id, { status: 'loading' })
      batch.push(id)
    }
    publish()
  }

  // Looks up the IDs that have never been looked up.
  const request = (ids: readonly string[]) => {
    enqueue(
      Array.from(new Set(ids.map((id) => id.toLowerCase()))).filter(
        (id) => !entries.has(id),
      ),
    )
  }

  const retry = (id: string) => {
    const key = id.toLowerCase()
    if (entries.get(key)?.status === 'failed') enqueue([key])
  }

  return {
    request,
    retry,
    subscribe: (listener: () => void) => {
      listeners.add(listener)
      return () => {
        listeners.delete(listener)
      }
    },
    get: (id: string) => entries.get(id.toLowerCase()),
    // The IDs to show as links: every one looked up, except those with no record.
    linkableIds: () => linkableIds,
    // Resolves with null when there is no session to open.
    load: (id: string) => {
      request([id])
      retry(id)
      return new Promise<Session | null>((resolve) => {
        const resolveWhenSettled = () => {
          const entry = entries.get(id.toLowerCase())
          if (entry?.status === 'loading') return
          listeners.delete(resolveWhenSettled)
          resolve(entry?.status === 'found' ? entry.session : null)
        }
        listeners.add(resolveWhenSettled)
        resolveWhenSettled()
      })
    },
    // For sessions the list shows: its data is newer, and they have to be looked
    // up again once they leave it.
    forget: (ids: readonly string[]) => {
      let forgotten = false
      for (const id of ids) {
        forgotten = entries.delete(id.toLowerCase()) || forgotten
      }
      if (forgotten) publish()
    },
  }
}

const subscribeToNothing = () => () => undefined
const noIds: ReadonlySet<string> = new Set()

export function useReferencedSession(
  store: ReferencedSessionStore | undefined,
  id: string | null,
) {
  return useSyncExternalStore(store?.subscribe ?? subscribeToNothing, () =>
    id === null ? undefined : store?.get(id),
  )
}

export function useReferencedSessionIds(
  store: ReferencedSessionStore | undefined,
) {
  return useSyncExternalStore(
    store?.subscribe ?? subscribeToNothing,
    () => store?.linkableIds() ?? noIds,
  )
}
