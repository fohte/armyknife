import type { PendingCard, Session } from '#types'

export function sessionWaitingForCritReview(
  id: string,
  overrides: Partial<Session> = {},
): Session {
  return {
    id,
    category: 'needs_action',
    kind: null,
    isPaused: false,
    title: 'Publish the sample setting',
    preview: null,
    elapsedSeconds: 240,
    unread: false,
    task: null,
    repo: 'example/service',
    project: 'service refresh',
    parent: null,
    ancestorSessionIds: ['fixture-parent'],
    pullRequest: null,
    isWaitingForCritReview: true,
    webUis: [
      {
        name: 'crit',
        url: `http://127.0.0.1:4100/${id}`,
        exposedUrl: `https://crit.example/${id}`,
      },
    ],
    ...overrides,
  }
}

// A to-do of the given session itself; a larger seq has waited less.
export function sampleTodo(
  session: Session,
  seq: number,
  {
    folded = false,
    detail = null,
  }: { folded?: boolean; detail?: string | null } = {},
): PendingCard {
  return {
    sessionId: session.id,
    sessionTitle: session.title,
    own: true,
    item: {
      type: 'todo',
      seq,
      title: `Sample to-do ${String(seq)}`,
      detail,
      folded,
      addedFolded: false,
      completed: false,
      resolution: null,
      createdAt: `2026-01-01T00:${String(seq).padStart(2, '0')}:00Z`,
      comment: null,
    },
  }
}
