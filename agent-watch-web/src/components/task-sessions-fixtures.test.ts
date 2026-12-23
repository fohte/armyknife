import type { Session } from '#types'

const states = {
  question: { category: 'needs_action', kind: 'Question' },
  working: { category: 'in_progress', kind: null },
  closed: { category: 'done', kind: null, isClosed: true },
} as const

export function relatedSession(
  id: string,
  title: string,
  state: keyof typeof states,
  ageMinutes: number,
): Session {
  return {
    ...states[state],
    id,
    title,
    updatedAt: new Date(Date.now() - ageMinutes * 60_000).toISOString(),
    isPaused: false,
    preview: null,
    elapsedSeconds: 0,
    unread: false,
    task: null,
    repo: 'sample-org/example-service',
    project: 'example-service',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
  }
}

// Out of order, as the server may answer.
export function fewSessions() {
  return [
    relatedSession('closed-1', 'Count the retries', 'closed', 180),
    relatedSession(
      'working-1',
      'Read the retry limit and the wait from the config file',
      'working',
      12,
    ),
    relatedSession('question-1', 'Pick the retry limit', 'question', 4),
  ]
}
