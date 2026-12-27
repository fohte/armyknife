import type { Session } from '#types'

export const failedUntilDoneFields: Pick<
  Session,
  'untilDoneNeedsAction' | 'untilDoneResult'
> = {
  untilDoneNeedsAction: true,
  untilDoneResult: {
    outcome: 'failed',
    taskId: 'sample-task',
    targets: [
      {
        id: 'sample-target',
        kind: 'github_pull_request',
        reference: 'sample-target',
        title: 'Sample target',
        url: null,
        state: 'failed',
      },
    ],
    occurredAt: '2035-01-01T00:00:00Z',
    reason: 'Sample target failed',
  },
}
