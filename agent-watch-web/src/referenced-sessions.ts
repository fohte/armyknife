import { createContext } from 'react'

import { createReferenceStore, type ReferenceStore } from '#reference-store'
import { isSession } from '#session-feed'
import { requestPostJson } from '#session-operation-http'
import type { Session } from '#types'

export type ReferencedSessions = {
  store: ReferenceStore<Session>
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

function requestSessions(ids: string[], options?: { wait: true }) {
  return requestPostJson('/api/references', isReferencesResponse, {
    payload: { sessions: ids, ...options },
  }).map(
    ({ sessions }) =>
      new Map(
        sessions.map((session) => [
          session.id.toLowerCase(),
          {
            ...session,
            isUnlisted: true,
            // The tree leaves out ended sessions, so theirs cannot be shown.
            ...(session.isEnded === true ? { hasSessionTree: false } : {}),
          },
        ]),
      ),
  )
}

// The server does not cache what tq and GitHub say about an unlisted session, so
// the first answer of a lookup can lack tasks and pull requests already shown.
function keepTasksAndPullRequests(shown: Session, next: Session): Session {
  const { task, tasks, pullRequest, pullRequests } = shown
  return {
    ...next,
    task,
    pullRequest,
    ...(tasks === undefined ? {} : { tasks }),
    ...(pullRequests === undefined ? {} : { pullRequests }),
  }
}

export function createReferencedSessionStore() {
  // shortcut: a found session stays cached until the list shows it or the page
  // reloads, so a rename from outside this page is not reflected until then.
  return createReferenceStore<Session>({
    lookUp: (ids) => requestSessions(ids),
    // The first answer does not wait for tq and GitHub.
    complete: (ids) => requestSessions(ids, { wait: true }),
    carryOver: keepTasksAndPullRequests,
    keyOf: (id) => id.toLowerCase(),
  })
}
