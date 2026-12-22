import type { Session } from '#types'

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
