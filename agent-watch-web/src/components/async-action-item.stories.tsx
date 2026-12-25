import '#components/async-action-feedback-host.css'

import type { Decorator, Meta, StoryObj } from '@storybook/react-vite'

import type { AsyncAction } from '#async-action-feedback'
import { AsyncActionItem } from '#components/async-action-item'
import {
  resultFor,
  resultIssue,
  resultPullRequest,
  withGithubItem,
} from '#components/async-action-result-fixtures.test'
import type { CodeBlockRunState } from '#components/code-block-toolbar'
import { CommandCode } from '#components/command-code'
import { UserWithContent } from '#components/user-with-content'
import type { ChatItem } from '#types'

const meta = {
  component: AsyncActionItem,
  args: {
    action: {
      id: 1,
      kind: 'merge',
      sessionId: 'sample-session',
      sessionTitle: 'Review the deployment plan',
      pullRequestNumber: 42,
      status: 'merging',
      createdAt: 1_800_000_000_000,
    },
    form: 'toast',
  },
  decorators: [
    (Story, context) =>
      context.id.includes('rewind') ? (
        <Story />
      ) : context.args.form === 'toast' ? (
        <div className="async-action-toast-stack">
          <Story />
        </div>
      ) : (
        <Story />
      ),
  ],
} satisfies Meta<typeof AsyncActionItem>

export default meta
type Story = StoryObj<typeof meta>

type FeedbackComparisonState = 'running' | 'succeeded' | 'failed'

function RewindCloseComparison({ state }: { state: FeedbackComparisonState }) {
  const rewindStatus =
    state === 'running'
      ? 'rewinding'
      : state === 'succeeded'
        ? 'rewound'
        : 'rewindFailed'
  const closeStatus =
    state === 'running'
      ? 'closing'
      : state === 'succeeded'
        ? 'closed'
        : 'closeFailed'
  const renderItem = (
    kind: 'rewind' | 'close',
    status: typeof rewindStatus | typeof closeStatus,
  ) => (
    <div>
      <h3>{kind === 'rewind' ? 'Rewind' : 'Close'}</h3>
      <div
        className="async-action-toast-stack"
        style={{
          position: 'static',
          width: '100%',
          maxHeight: 'none',
          flexDirection: 'column',
          overflow: 'visible',
          pointerEvents: 'auto',
        }}
      >
        <AsyncActionItem
          action={{
            id: kind === 'rewind' ? 1 : 2,
            kind,
            sessionId: 'example-session',
            sessionTitle: 'Review the example request',
            status,
            ...(state === 'failed'
              ? {
                  error: `The example session could not be ${kind === 'rewind' ? 'rewound' : 'closed'}.`,
                }
              : {}),
            createdAt: 1_800_000_000_000,
          }}
          form="toast"
          onRetry={() => undefined}
          onDetails={() => undefined}
        />
      </div>
    </div>
  )

  return (
    <div
      style={{
        display: 'grid',
        gridTemplateColumns: 'repeat(2, minmax(0, 1fr))',
        gap: 24,
        maxWidth: 900,
        padding: 32,
      }}
    >
      {renderItem('rewind', rewindStatus)}
      {renderItem('close', closeStatus)}
    </div>
  )
}

function RewindCloseAllStatesComparison() {
  return (
    <div style={{ display: 'grid', gap: 24, padding: 32 }}>
      {(['running', 'succeeded', 'failed'] as const).map((state) => (
        <section key={state}>
          <h2>
            {state === 'running'
              ? 'Running'
              : state === 'succeeded'
                ? 'Succeeded'
                : 'Failed'}
          </h2>
          <RewindCloseComparison state={state} />
        </section>
      ))}
    </div>
  )
}

export const MergeIsRunning: Story = {
  name: 'The merge is running in a toast.',
}

export const RewindIsRunningBesideClose: Story = {
  name: 'The running rewind matches the running close toast.',
  render: () => <RewindCloseComparison state="running" />,
}

export const RewindSucceededBesideClose: Story = {
  name: 'The successful rewind matches the successful close toast.',
  render: () => <RewindCloseComparison state="succeeded" />,
}

export const RewindFailedBesideClose: Story = {
  name: 'The failed rewind avoids replaying an ambiguous operation.',
  render: () => <RewindCloseComparison state="failed" />,
}

export const RewindAndCloseFeedbackComparison: Story = {
  name: 'Rewind and Close feedback is compared across each outcome.',
  render: () => <RewindCloseAllStatesComparison />,
}

export const MergeSucceededInActivity: Story = {
  name: 'The merge result appears in the Activity list.',
  args: {
    form: 'row',
    action: { ...meta.args.action, status: 'merged' },
  },
}

const changesRequestedAction: AsyncAction = {
  id: 7,
  kind: 'until_done',
  sessionId: 'example-wait-session',
  sessionTitle: 'Review the example rollout',
  untilDoneTarget: 'PR #42 was not approved',
  changesRequested: true,
  status: 'untilDoneResumed',
  createdAt: 1_800_000_000_000,
}

export const WaitResumedForChangesRequested: Story = {
  name: 'The toast marks a resume for changes requested with a red ±.',
  args: { action: changesRequestedAction, onOpenSession: () => undefined },
}

export const WaitResumedForChangesRequestedInActivity: Story = {
  name: 'Activity marks a resume for changes requested with a red ±.',
  args: {
    form: 'row',
    action: changesRequestedAction,
    onOpenSession: () => undefined,
  },
}

const launchAction: AsyncAction = {
  id: 6,
  kind: 'launch',
  sessionId: 'example-launch-session',
  sessionTitle: 'Review the example rollout',
  initialMessage: 'Review the rollout plan.\nCompare the fallback options.',
  repo: 'example-org/example-service',
  status: 'launching',
  createdAt: 1_800_000_000_000,
}

export const SessionIsStarting: Story = {
  name: 'The toast shows the first message and repository while starting.',
  args: { form: 'toast', action: launchAction },
}

export const SessionStartedInActivity: Story = {
  name: 'Activity keeps a started session with an Open action.',
  args: {
    form: 'row',
    action: { ...launchAction, status: 'launched' },
    onOpenSession: () => undefined,
  },
}

export const SessionStartFailed: Story = {
  name: 'The failed launch toast shows its reason, Retry, and Details.',
  args: {
    form: 'toast',
    action: {
      ...launchAction,
      status: 'launchFailed',
      error: 'The example session could not be started.',
    },
  },
}

export const PullRequestWasAlreadyMerged: Story = {
  name: 'The toast reports that the pull request was already merged.',
  args: { action: { ...meta.args.action, status: 'alreadyMerged' } },
}

export const MergeWasAddedToQueue: Story = {
  name: 'The queued merge appears in the Activity list.',
  args: {
    form: 'row',
    action: {
      ...meta.args.action,
      status: 'queued',
      message: 'It merges when the queue’s checks pass.',
    },
  },
}

export const QueuedMergeToastOnIPhone: Story = {
  name: 'The queued merge appears in an iPhone toast.',
  parameters: { viewport: { defaultViewport: 'mobile2' } },
  args: {
    form: 'toast',
    action: {
      ...meta.args.action,
      status: 'queued',
      message: 'It merges when the queue’s checks pass.',
    },
  },
  decorators: [
    (Story) => (
      <div
        className="story-mobile-layout"
        style={{
          boxSizing: 'border-box',
          width: '100%',
          maxWidth: 390,
          padding: 16,
        }}
      >
        <Story />
      </div>
    ),
  ],
}

export const QueuedMergeLineOnIPhone: Story = {
  name: 'The conversation marks the merge as queued on an iPhone.',
  parameters: { viewport: { defaultViewport: 'mobile2' } },
  args: {
    form: 'line',
    action: {
      ...meta.args.action,
      status: 'queued',
      message: 'It merges when the queue’s checks pass.',
    },
  },
  decorators: [
    (Story) => (
      <div
        className="story-mobile-layout"
        style={{
          boxSizing: 'border-box',
          width: '100%',
          maxWidth: 390,
          padding: 16,
        }}
      >
        <Story />
      </div>
    ),
  ],
}

export const MergeFailureCanBeRetried: Story = {
  name: 'The failed merge offers Retry and Details.',
  args: {
    action: {
      ...meta.args.action,
      status: 'mergeFailed',
      error: 'The branch changed after confirmation.',
    },
  },
}

export const FailedMergeToastOnIPhone: Story = {
  name: 'An iPhone merge toast shows its failure reason and actions.',
  parameters: { viewport: { defaultViewport: 'mobile2' } },
  args: {
    form: 'toast',
    action: {
      ...meta.args.action,
      status: 'mergeFailed',
      error: 'The example branch changed after confirmation.',
    },
  },
  decorators: [
    (Story) => (
      <div
        className="story-mobile-layout"
        style={{
          boxSizing: 'border-box',
          width: '100%',
          maxWidth: 390,
          padding: 16,
        }}
      >
        <Story />
      </div>
    ),
  ],
}

export const CloseIsRunningInConversation: Story = {
  name: 'The conversation shows a running close action.',
  args: {
    form: 'line',
    action: {
      id: 1,
      sessionId: 'sample-session',
      sessionTitle: 'Review the deployment plan',
      kind: 'close',
      status: 'closing',
      createdAt: 1_800_000_000_000,
    },
  },
}

export const CloseSucceededInActivity: Story = {
  name: 'A successful close remains in Activity.',
  args: {
    form: 'row',
    action: {
      id: 2,
      sessionId: 'sample-session',
      sessionTitle: 'Review the deployment plan',
      kind: 'close',
      status: 'closed',
      createdAt: 1_800_000_000_000,
    },
  },
}

export const ClosedSessionToastOnIPhone: Story = {
  name: 'A closed session result appears in an iPhone toast.',
  parameters: { viewport: { defaultViewport: 'mobile2' } },
  args: {
    form: 'toast',
    action: {
      id: 3,
      sessionId: 'example-session',
      sessionTitle: 'Review the example configuration',
      kind: 'close',
      status: 'closed',
      createdAt: 1_800_000_000_000,
    },
  },
  decorators: [
    (Story) => (
      <div
        className="story-mobile-layout"
        style={{
          boxSizing: 'border-box',
          width: '100%',
          maxWidth: 390,
          padding: 16,
        }}
      >
        <Story />
      </div>
    ),
  ],
}

export const CloseFailedAndCanBeRetried: Story = {
  name: 'A close failure without checks shows its message and Retry.',
  args: {
    action: {
      id: 2,
      sessionId: 'sample-session',
      sessionTitle: 'Review the deployment plan',
      kind: 'close',
      status: 'closeFailed',
      error: 'The session could not be closed.',
      createdAt: 1_800_000_000_000,
    },
  },
}

const failedCloseInActivity = {
  id: 3,
  sessionId: 'example-session',
  sessionTitle: 'Review the example configuration',
  kind: 'close' as const,
  discardable: true,
  status: 'closeFailed' as const,
  error: 'The session could not be closed.',
  createdAt: 1_800_000_000_000,
}

const failedCloseWithDiscard = {
  ...failedCloseInActivity,
  checks: {
    path: '/worktrees/example-project',
    files: ['src/example.ts'],
    changes: [{ status: 'M' as const, path: 'src/example.ts' }],
    commits: [],
    branch: 'feature/example-work',
    merged: true,
    reason: null,
    processes: [],
    commitInspectionUnavailable: false,
    processInspectionUnavailable: false,
    worktrees: [
      {
        sessionId: 'example-session',
        path: '/worktrees/example-project',
        changes: [{ status: 'M' as const, path: 'src/example.ts' }],
        commits: [],
        commitInspectionUnavailable: false,
        branch: 'feature/example-work',
      },
    ],
  },
}

export const CloseFailureOffersDiscardInToast: Story = {
  name: 'The toast offers to keep or discard the worktree after Close fails.',
  args: {
    form: 'toast',
    action: failedCloseWithDiscard,
    onCloseKeepWorktree: () => undefined,
    onDiscardChanges: () => undefined,
    onRetry: () => undefined,
    onDetails: () => undefined,
  },
}

export const CloseFailureOffersDiscardInActivity: Story = {
  name: 'Activity offers to keep or discard the worktree after Close fails.',
  args: {
    form: 'row',
    action: failedCloseWithDiscard,
    onCloseKeepWorktree: () => undefined,
    onDiscardChanges: () => undefined,
    onRetry: () => undefined,
    onOpenInTerminal: () => undefined,
  },
}

export const CloseFailureOffersDiscardInConversation: Story = {
  name: 'The conversation line offers to keep or discard the worktree.',
  args: {
    form: 'line',
    action: failedCloseWithDiscard,
    onCloseKeepWorktree: () => undefined,
    onDiscardChanges: () => undefined,
    onRetry: () => undefined,
    onDetails: () => undefined,
  },
}

export const UncommittedFilesAreListed: Story = {
  name: 'Activity lists every uncommitted file.',
  args: {
    form: 'row',
    action: {
      ...failedCloseInActivity,
      checks: {
        path: '/worktrees/example-project',
        files: ['src/example.ts', 'src/example.test.ts'],
        changes: [
          { status: 'M', path: 'src/example.ts' },
          { status: '??', path: 'src/example.test.ts' },
        ],
        commits: [],
        branch: 'feature/example-work',
        merged: true,
        reason: null,
        processes: [],
        commitInspectionUnavailable: false,
        processInspectionUnavailable: false,
        worktrees: [
          {
            sessionId: 'example-session',
            path: '/worktrees/example-project',
            changes: [
              { status: 'M' as const, path: 'src/example.ts' },
              { status: '??' as const, path: 'src/example.test.ts' },
            ],
            commits: [],
            commitInspectionUnavailable: false,
            branch: 'feature/example-work',
          },
        ],
      },
    },
  },
}

export const NewChangesRequireAnotherReview: Story = {
  name: 'The changed worktree can be reviewed again before discarding.',
  args: {
    form: 'row',
    action: {
      id: 9,
      sessionId: 'example-session',
      sessionTitle: 'Review the example configuration',
      kind: 'discard',
      status: 'deleteChanged',
      message: 'Changed after you confirmed: 1 new file and 1 new commit.',
      checks: {
        path: '/worktrees/example-project',
        files: ['src/example.ts', 'tmp/example-output.log'],
        changes: [
          { status: 'M', path: 'src/example.ts' },
          { status: '??', path: 'tmp/example-output.log' },
        ],
        commits: [
          {
            sha: '2222222222222222222222222222222222222222',
            subject: 'add example output',
          },
        ],
        branch: 'feature/example-work',
        merged: true,
        reason: null,
        processes: [],
        commitInspectionUnavailable: false,
        processInspectionUnavailable: false,
        worktrees: [],
      },
      createdAt: 1_800_000_000_000,
    },
    onReviewDiscardAgain: () => undefined,
    onCloseKeepWorktree: () => undefined,
  },
}

export const RunningProcessBlocksDiscard: Story = {
  name: 'A running process blocks discard and can be retried.',
  args: {
    action: {
      id: 10,
      sessionId: 'example-session',
      sessionTitle: 'Review the example configuration',
      kind: 'discard',
      status: 'deleteBlocked',
      message:
        'Running in the worktree: 12345 (example-server). Stop it, then Retry.',
      error: 'The worktree still has a running process.',
      checks: {
        path: '/worktrees/example-project',
        files: ['src/example.ts'],
        changes: [{ status: 'M', path: 'src/example.ts' }],
        commits: [],
        branch: 'feature/example-work',
        merged: true,
        reason: null,
        processes: [{ pid: 12345, name: 'example-server' }],
        commitInspectionUnavailable: false,
        processInspectionUnavailable: false,
        worktrees: [],
      },
      createdAt: 1_800_000_000_000,
    },
    onRetry: () => undefined,
    onOpenInTerminal: () => undefined,
    onCloseKeepWorktree: () => undefined,
  },
}

export const DiscardIsInProgress: Story = {
  name: 'The confirmed discard is removing the worktree.',
  args: {
    action: {
      id: 11,
      sessionId: 'example-session',
      sessionTitle: 'Review the example configuration',
      kind: 'discard',
      status: 'deleting',
      createdAt: 1_800_000_000_000,
    },
  },
}

export const SessionClosesAfterDiscard: Story = {
  name: 'The session closes after the confirmed discard succeeds.',
  args: {
    action: {
      id: 12,
      sessionId: 'example-session',
      sessionTitle: 'Review the example configuration',
      kind: 'discard',
      status: 'closed',
      createdAt: 1_800_000_000_000,
    },
  },
}

export const DiscardFailureCanBeRetried: Story = {
  name: 'A discard failure shows its message and retry action.',
  args: {
    action: {
      id: 13,
      sessionId: 'example-session',
      sessionTitle: 'Review the example configuration',
      kind: 'discard',
      status: 'deleteFailed',
      error: 'The worktree could not be deleted.',
      createdAt: 1_800_000_000_000,
    },
    onRetry: () => undefined,
    onDetails: () => undefined,
  },
}

export const UnmergedBranchShowsItsReason: Story = {
  name: 'Activity shows the unmerged branch and reason.',
  args: {
    form: 'row',
    action: {
      ...failedCloseInActivity,
      checks: {
        path: '/worktrees/example-project',
        files: [],
        changes: [],
        commits: [
          {
            sha: '1111111111111111111111111111111111111111',
            subject: 'add example implementation',
          },
        ],
        branch: 'feature/example-work',
        merged: false,
        reason: 'The example pull request is still open.',
        processes: [],
        commitInspectionUnavailable: false,
        processInspectionUnavailable: false,
        worktrees: [],
      },
    },
  },
}

export const RunningProcessesAreListed: Story = {
  name: 'Activity lists each running process.',
  args: {
    form: 'row',
    action: {
      ...failedCloseInActivity,
      checks: {
        path: '/worktrees/example-project',
        files: [],
        changes: [],
        commits: [],
        branch: 'feature/example-work',
        merged: true,
        reason: null,
        processes: [
          { pid: 12345, name: 'example-server' },
          { pid: 23456, name: 'example-watcher' },
        ],
        commitInspectionUnavailable: false,
        processInspectionUnavailable: false,
        worktrees: [],
      },
    },
  },
}

export const AllThreeChecksAreVisible: Story = {
  name: 'Activity shows all three checks together.',
  args: {
    form: 'row',
    action: {
      ...failedCloseInActivity,
      checks: {
        path: '/worktrees/example-project',
        files: ['src/example.ts'],
        changes: [{ status: 'M', path: 'src/example.ts' }],
        commits: [
          {
            sha: '1111111111111111111111111111111111111111',
            subject: 'add example implementation',
          },
        ],
        branch: 'feature/example-work',
        merged: false,
        reason: 'The example pull request is still open.',
        processes: [{ pid: 12345, name: 'example-server' }],
        commitInspectionUnavailable: false,
        processInspectionUnavailable: false,
        worktrees: [],
      },
    },
  },
}

export const ProcessCheckIsUnavailable: Story = {
  name: 'Activity marks an unavailable process check.',
  args: {
    form: 'row',
    action: {
      ...failedCloseInActivity,
      checks: {
        path: '/worktrees/example-project',
        files: [],
        changes: [],
        commits: [],
        branch: null,
        merged: null,
        reason: null,
        processes: [],
        commitInspectionUnavailable: false,
        processInspectionUnavailable: true,
        worktrees: [],
      },
    },
  },
}

const commandAction = {
  id: 4,
  sessionId: 'example-session',
  sessionTitle: 'Review the example output',
  kind: 'command' as const,
  command: "printf 'sample output'",
  status: 'runningCommand' as const,
  createdAt: 1_800_000_000_000,
}

const reviewDocumentAction = {
  id: 5,
  sessionId: 'sample-session',
  sessionTitle: 'Review the example request',
  kind: 'review_document' as const,
  reviewDocumentAction: 'Post comment' as const,
  status: 'reviewDocumentActionRunning' as const,
  createdAt: 1_800_000_000_000,
}

export const ReviewDocumentPostIsInProgress: Story = {
  name: 'Posting an issue comment shows an in-progress action',
  args: { form: 'toast', action: reviewDocumentAction },
}

export const ReviewDocumentPostSucceeded: Story = {
  name: 'A post whose response has no URL names the button and has no link',
  args: {
    form: 'toast',
    action: {
      ...reviewDocumentAction,
      status: 'reviewDocumentActionSucceeded',
    },
  },
}

function succeededAction(did: string, item: typeof resultIssue) {
  return {
    ...reviewDocumentAction,
    status: 'reviewDocumentActionSucceeded' as const,
    result: resultFor(did, item),
  }
}

export const PostedCommentToast: Story = {
  name: 'A posted comment links to the issue in the toast',
  decorators: [withGithubItem(resultIssue)],
  args: {
    form: 'toast',
    action: succeededAction('Posted comment on', resultIssue),
  },
}

export const PostedCommentLine: Story = {
  name: 'A posted comment links to the issue in the conversation line',
  decorators: [withGithubItem(resultIssue)],
  args: {
    form: 'line',
    time: '12:31',
    action: succeededAction('Posted comment on', resultIssue),
  },
}

// The Activity list is what puts the time at the right of a row.
const inActivityList: Decorator = (Story) => (
  <div className="async-action-activity-list">
    <div>
      <Story />
    </div>
  </div>
)

export const PostedCommentRow: Story = {
  name: 'A posted comment links to the issue in Activity',
  decorators: [inActivityList, withGithubItem(resultIssue)],
  args: {
    form: 'row',
    time: '12:31',
    action: succeededAction('Posted comment on', resultIssue),
  },
}

export const PostedCommentToastOnIPhone: Story = {
  ...PostedCommentToast,
  name: 'A posted comment links to the issue in an iPhone toast',
  globals: { viewport: { value: 'mobile2' } },
}

export const PostedCommentRowOnIPhone: Story = {
  ...PostedCommentRow,
  name: 'A posted comment links to the issue in iPhone Activity',
  globals: { viewport: { value: 'mobile2' } },
}

export const CreatedPullRequestRow: Story = {
  name: 'A created pull request is linked from Activity',
  decorators: [inActivityList, withGithubItem(resultPullRequest)],
  args: {
    form: 'row',
    time: '12:18',
    action: succeededAction('Created', resultPullRequest),
  },
}

export const UpdatedIssueRow: Story = {
  name: 'An updated issue is linked from Activity',
  decorators: [inActivityList, withGithubItem(resultIssue)],
  args: {
    form: 'row',
    time: '12:05',
    action: succeededAction('Updated', resultIssue),
  },
}

export const PostedRepliesRow: Story = {
  name: 'Posted replies link to the pull request from Activity',
  decorators: [inActivityList, withGithubItem(resultPullRequest)],
  args: {
    form: 'row',
    time: '11:52',
    action: succeededAction('Posted replies on', resultPullRequest),
  },
}

export const ReviewDocumentPostFailed: Story = {
  name: 'A failed issue comment post can be retried',
  args: {
    form: 'toast',
    action: {
      ...reviewDocumentAction,
      status: 'reviewDocumentActionFailed',
      error: 'The remote issue could not be updated.',
    },
  },
}

const reviewDocumentUpdateAction = {
  ...reviewDocumentAction,
  reviewDocumentAction: 'Update PR #73',
}

export const ReviewDocumentPrUpdateIsInProgress: Story = {
  name: 'Updating an existing pull request shows its number',
  args: { form: 'toast', action: reviewDocumentUpdateAction },
}

export const ReviewDocumentPrUpdateFailed: Story = {
  name: 'A failed pull request update names the existing pull request',
  args: {
    form: 'toast',
    action: {
      ...reviewDocumentUpdateAction,
      status: 'reviewDocumentActionFailed',
      error: 'The existing pull request could not be updated.',
    },
  },
}

type RunCommandSceneState = 'running' | 'succeeded' | 'failed'

const COMMAND_STATES: Record<RunCommandSceneState, CodeBlockRunState> = {
  running: { status: 'running', elapsedSeconds: 2 },
  succeeded: { status: 'succeeded' },
  failed: { status: 'failed', exitCode: 1 },
}

function RunCommandFeedbackScene({
  state,
  mobile,
  outputHighlighted = false,
}: {
  state: RunCommandSceneState
  mobile: boolean
  outputHighlighted?: boolean
}) {
  const action: AsyncAction = {
    ...commandAction,
    createdAt: new Date('2030-09-12T03:03:00.000Z').getTime(),
    status:
      state === 'running'
        ? 'runningCommand'
        : state === 'succeeded'
          ? 'ranCommand'
          : 'commandFailed',
    ...(state === 'failed' ? { exitCode: 1 } : {}),
  }
  const resultMessage: Extract<ChatItem, { type: 'user' }> | null =
    state === 'running'
      ? null
      : {
          type: 'user',
          timestamp: '2030-09-12T03:03:00.000Z',
          text: `Command exited with code ${state === 'succeeded' ? '0' : '1'} in /workspace/example.

Command:
\`\`\`text
$ printf 'sample output'
\`\`\`

Output:
\`\`\`text
${state === 'succeeded' ? 'sample output' : 'sample error'}
\`\`\``,
        }
  const time = '12:03'

  return (
    <div
      style={{
        boxSizing: 'border-box',
        minHeight: '100vh',
        padding: mobile ? '20px 16px 140px' : '48px 32px 160px',
        background: '#0a0a0a',
        color: 'var(--aw-text-body)',
      }}
    >
      <main
        style={{
          boxSizing: 'border-box',
          display: 'flex',
          width: '100%',
          maxWidth: 760,
          minHeight: mobile ? 'calc(100vh - 160px)' : 'calc(100vh - 208px)',
          flexDirection: 'column',
          gap: 18,
          margin: '0 auto',
          padding: mobile ? 0 : 24,
          border: mobile ? '0' : '1px solid var(--aw-border-control)',
          background: '#0f0f0f',
        }}
      >
        <header
          style={{
            borderBottom: '1px solid var(--aw-border-control)',
            paddingBottom: 12,
            color: 'var(--aw-text-primary)',
            fontSize: 13,
          }}
        >
          example/web-app · Review the command output
        </header>
        <section
          style={{
            display: 'flex',
            flexDirection: 'column',
            gap: 10,
            padding: mobile ? 12 : 16,
            border: '1px solid var(--aw-border-control)',
            background: 'var(--aw-bg-popover)',
          }}
        >
          <p style={{ margin: 0, color: 'var(--aw-text-body)', fontSize: 13 }}>
            Run{' '}
            <CommandCode
              code="! printf 'sample output'"
              state={COMMAND_STATES[state]}
            />{' '}
            to check the example output.
          </p>
        </section>
        {resultMessage !== null ? (
          <UserWithContent
            message={resultMessage}
            now={new Date('2030-09-12T03:03:00.000Z')}
            commandOutputHighlighted={outputHighlighted}
          />
        ) : null}
        <div style={{ marginTop: 'auto', paddingTop: 4 }}>
          {/* The result frame takes the place of the line once the command ends. */}
          {state === 'running' ? (
            <AsyncActionItem action={action} form="line" time={time} />
          ) : null}
        </div>
        <div
          style={{
            minHeight: 42,
            border: '1px solid var(--aw-border-control)',
            padding: '12px 14px',
            color: 'var(--aw-text-muted)',
            fontSize: 12,
          }}
        >
          Message the session
        </div>
      </main>
      {!outputHighlighted ? (
        <div className="async-action-toast-stack">
          <AsyncActionItem
            action={action}
            form="toast"
            onDismiss={() => undefined}
            onShowOutput={() => undefined}
          />
        </div>
      ) : null}
    </div>
  )
}

export const RunCommandIsRunning: Story = {
  name: 'A running command appears in a toast with Cancel.',
  args: { form: 'toast', action: commandAction },
}

export const RunningRunCommandInActivity: Story = {
  name: 'Activity lists a running command with Cancel.',
  args: {
    form: 'row',
    action: commandAction,
  },
}

export const RunCommandIsCancelling: Story = {
  name: 'The toast says the command is being cancelled.',
  args: {
    form: 'toast',
    action: { ...commandAction, status: 'cancellingCommand' },
  },
}

export const CancellingRunCommandInActivity: Story = {
  name: 'Activity lists a command that is being cancelled.',
  args: {
    form: 'row',
    action: { ...commandAction, status: 'cancellingCommand' },
  },
}

export const RunCommandCancelled: Story = {
  name: 'A cancelled command appears in a toast.',
  args: {
    form: 'toast',
    action: { ...commandAction, status: 'cancelledCommand' },
  },
}

export const CancelledRunCommandInActivity: Story = {
  name: 'Activity keeps a cancelled command.',
  args: {
    form: 'row',
    action: { ...commandAction, status: 'cancelledCommand' },
  },
}

export const RunCommandIsCancellingInConversation: Story = {
  name: 'The conversation shows that the command is being cancelled.',
  args: {
    form: 'line',
    action: { ...commandAction, status: 'cancellingCommand' },
    time: '12:03',
  },
}

export const RunCommandCancelledInConversation: Story = {
  name: 'The conversation keeps a cancelled command whose result is not delivered.',
  args: {
    form: 'line',
    action: {
      ...commandAction,
      status: 'cancelledCommand',
      undelivered: true,
    },
    time: '12:03',
  },
}

export const RunCommandSucceeded: Story = {
  name: 'A successful command appears in a toast.',
  args: {
    form: 'toast',
    action: { ...commandAction, status: 'ranCommand' },
  },
}

export const SuccessfulRunCommandInActivity: Story = {
  name: 'Activity keeps a successful command result.',
  args: {
    form: 'row',
    action: { ...commandAction, status: 'ranCommand' },
  },
}

export const RunCommandFailed: Story = {
  name: 'A failed command offers its output in a toast.',
  args: {
    form: 'toast',
    action: { ...commandAction, status: 'commandFailed', exitCode: 1 },
  },
}

export const FailedRunCommandInActivity: Story = {
  name: 'Activity offers output for a failed command.',
  args: {
    form: 'row',
    action: { ...commandAction, status: 'commandFailed', exitCode: 1 },
  },
}

export const RunCommandIsRunningInConversation: Story = {
  name: 'The conversation shows a running command.',
  args: { form: 'line', action: commandAction, time: '12:03' },
}

export const RunCommandFailedInConversation: Story = {
  name: 'The conversation keeps a failed command that has no result.',
  args: {
    form: 'line',
    action: {
      ...commandAction,
      status: 'commandFailed',
      error: 'session has ended',
      retryable: false,
    },
    time: '12:03',
  },
}

function commandSceneStory(
  state: RunCommandSceneState,
  mobile: boolean,
  outputHighlighted = false,
): Story {
  return {
    args: { form: 'row' },
    ...(mobile
      ? { parameters: { viewport: { defaultViewport: 'mobile2' } } }
      : {}),
    render: () => (
      <RunCommandFeedbackScene
        state={state}
        mobile={mobile}
        outputHighlighted={outputHighlighted}
      />
    ),
  }
}

export const RunCommandRunningSceneOnPc: Story = {
  name: 'The PC conversation shows a running command and its toast.',
  ...commandSceneStory('running', false),
}

export const RunCommandRunningSceneOnIPhone: Story = {
  name: 'The iPhone conversation shows a running command and its toast.',
  ...commandSceneStory('running', true),
}

export const RunCommandSucceededSceneOnPc: Story = {
  name: 'The PC conversation shows a successful command and its toast.',
  ...commandSceneStory('succeeded', false),
}

export const RunCommandSucceededSceneOnIPhone: Story = {
  name: 'The iPhone conversation shows a successful command and its toast.',
  ...commandSceneStory('succeeded', true),
}

export const RunCommandFailedSceneOnPc: Story = {
  name: 'The PC conversation shows a failed command and its toast.',
  ...commandSceneStory('failed', false),
}

export const RunCommandFailedSceneOnIPhone: Story = {
  name: 'The iPhone conversation shows a failed command and its toast.',
  ...commandSceneStory('failed', true),
}

export const FailedCommandOutputIsHighlightedOnPc: Story = {
  name: 'The PC conversation highlights a failed result after Show output.',
  ...commandSceneStory('failed', false, true),
}

export const FailedCommandOutputIsHighlightedOnIPhone: Story = {
  name: 'The iPhone conversation highlights a failed result after Show output.',
  ...commandSceneStory('failed', true, true),
}

export const UnsavedEditorInputRefusesCreatePr: Story = {
  name: 'The toast says the PR was not created because the editor has unsaved input.',
  args: {
    action: {
      id: 8,
      kind: 'review_document',
      reviewDocumentAction: 'Create PR',
      sessionId: 'example-session',
      sessionTitle: 'Review the example draft',
      status: 'editorUnsaved',
      createdAt: 1_800_000_000_000,
    },
    form: 'toast',
  },
}

export const UnresponsiveEditorRefusesCreatePr: Story = {
  name: 'The toast says the PR was not created because the editor is not responding, and offers to open the draft.',
  args: {
    action: {
      id: 9,
      kind: 'review_document',
      reviewDocumentAction: 'Create PR',
      sessionId: 'example-session',
      sessionTitle: 'Review the example draft',
      status: 'editorUnresponsive',
      createdAt: 1_800_000_000_000,
    },
    form: 'toast',
  },
}

export const PrDraftConflictShowsCompare: Story = {
  name: 'The toast explains that the draft changed and offers Compare.',
  args: {
    action: {
      id: 7,
      kind: 'review_document',
      reviewDocumentAction: 'Create PR',
      sessionId: 'example-session',
      sessionTitle: 'Review the example draft',
      status: 'prConflict',
      message:
        'The agent rewrote this draft at 14:20, after you opened it. Your edits are still in the panel. Compare them with the latest, pick one, then create the PR.',
      createdAt: 1_800_000_000_000,
    },
    form: 'toast',
    onCompareDraftConflict: () => undefined,
  },
}

export const PrDraftConflictShowsCompareOnIPhone: Story = {
  ...PrDraftConflictShowsCompare,
  name: 'The iPhone toast explains the draft rewrite and offers Compare.',
  parameters: { viewport: { defaultViewport: 'mobile2' } },
}

const untilDoneSet: AsyncAction = {
  id: 89,
  kind: 'until_done',
  sessionId: 'example-session-1',
  sessionTitle: 'Review the example rollout',
  sessionLabel: 'tq-58 · 2 sessions',
  untilDoneTarget: 'PR #12 is merged',
  status: 'untilDoneSet',
  createdAt: 1_800_000_000_000,
}

const untilDoneResumed: AsyncAction = {
  id: 90,
  kind: 'until_done',
  sessionId: 'example-session-1',
  sessionTitle: 'Review the example rollout',
  untilDoneTarget: 'PR #42 was merged',
  status: 'untilDoneResumed',
  createdAt: 1_800_000_000_000,
}

const untilDoneFailed: AsyncAction = {
  id: 91,
  kind: 'until_done',
  sessionId: 'example-session-2',
  sessionTitle: 'Update the example guide',
  untilDoneTarget: 'PR #43',
  status: 'untilDoneFailed',
  error: 'The example request was closed without merging.',
  createdAt: 1_800_000_000_000,
}

export const UntilDoneSetToast: Story = {
  name: 'The toast names the saved wait and counts its sessions.',
  args: {
    action: untilDoneSet,
    form: 'toast',
    onOpenSession: () => undefined,
  },
}

export const UntilDoneSetActivity: Story = {
  name: 'Activity links the saved wait to the session it was set on.',
  decorators: [inActivityList],
  args: {
    action: untilDoneSet,
    form: 'row',
    time: '14:20',
    onOpenSession: () => undefined,
  },
}

export const UntilDoneResumedToast: Story = {
  name: 'The success toast names the completed target and session.',
  args: {
    action: untilDoneResumed,
    form: 'toast',
    onOpenSession: () => undefined,
    onDetails: () => undefined,
  },
}

export const UntilDoneResumedActivity: Story = {
  name: 'Activity links the resumed session beside its target.',
  args: {
    action: untilDoneResumed,
    form: 'row',
    onOpenSession: () => undefined,
    onDetails: () => undefined,
  },
}

export const UntilDoneFailedToast: Story = {
  name: 'The failure toast names the target, reason, and actions.',
  args: {
    action: untilDoneFailed,
    form: 'toast',
    onOpenSession: () => undefined,
    onDetails: () => undefined,
  },
}

export const UntilDoneFailedActivity: Story = {
  name: 'Activity links the failed session beside its target.',
  args: {
    action: untilDoneFailed,
    form: 'row',
    onOpenSession: () => undefined,
    onDetails: () => undefined,
  },
}

export const UntilDoneResumedToastOnIPhone: Story = {
  ...UntilDoneResumedToast,
  name: 'The iPhone gives the resumed session a full-width Open action.',
  parameters: { viewport: { defaultViewport: 'mobile2' } },
}

export const UntilDoneResumedActivityOnIPhone: Story = {
  ...UntilDoneResumedActivity,
  name: 'iPhone Activity links the resumed session beside its target.',
  parameters: { viewport: { defaultViewport: 'mobile2' } },
}

export const UntilDoneFailedToastOnIPhone: Story = {
  ...UntilDoneFailedToast,
  name: 'The iPhone failure toast splits Open and Details evenly.',
  parameters: { viewport: { defaultViewport: 'mobile2' } },
}

export const UntilDoneFailedActivityOnIPhone: Story = {
  ...UntilDoneFailedActivity,
  name: 'iPhone Activity splits Open and Details beside the target.',
  parameters: { viewport: { defaultViewport: 'mobile2' } },
}

const restartAllAction: AsyncAction = {
  id: 92,
  kind: 'restart_all',
  sessionId: 'all-sessions',
  sessionTitle: 'All sessions',
  status: 'restartingAll',
  createdAt: 1_800_000_000_000,
}

const cancelAllRestartsAction: AsyncAction = {
  ...restartAllAction,
  id: 93,
  kind: 'cancel_all_restarts',
  status: 'cancelingAllRestarts',
}

export const RestartAllInProgress: Story = {
  name: 'Activity shows that all sessions are restarting.',
  args: { action: restartAllAction, form: 'row' },
}

export const RestartAllSchedulingInProgress: Story = {
  name: 'Activity shows that restarts are being scheduled.',
  args: {
    action: { ...restartAllAction, runningTitle: 'Scheduling restarts' },
    form: 'row',
  },
}

export const RestartAllStoppedUpdateInProgress: Story = {
  name: 'Activity shows that stopped sessions are being updated.',
  args: {
    action: { ...restartAllAction, runningTitle: 'Updating stopped sessions' },
    form: 'row',
  },
}

export const RestartAllSucceeded: Story = {
  name: 'Activity counts the restarted sessions and the later model change.',
  args: {
    action: {
      ...restartAllAction,
      status: 'restartedAll',
      title: 'Restarted 12 sessions',
      notes: [
        {
          tone: 'body',
          text: '8 stopped sessions get the latest model the next time they resume.',
        },
        { tone: 'muted', text: '3 excluded · 1 unknown' },
      ],
    },
    form: 'row',
  },
}

export const RestartAllScheduled: Story = {
  name: 'Activity separates scheduled restarts from the idle ones already done.',
  args: {
    action: {
      ...restartAllAction,
      status: 'restartedAll',
      title: '7 sessions restart when idle',
      notes: [{ tone: 'body', text: '5 idle sessions already restarted.' }],
    },
    form: 'row',
  },
}

export const RestartAllStoppedUpdated: Story = {
  name: 'The toast says that updated sessions stay stopped.',
  args: {
    action: {
      ...restartAllAction,
      status: 'restartedAll',
      title: 'Updated 8 stopped sessions',
      notes: [
        {
          tone: 'body',
          text: 'They stay stopped and get the latest model the next time they resume.',
        },
      ],
    },
    form: 'toast',
  },
}

export const RestartAllPartiallyFailed: Story = {
  name: 'Activity shows the failed session reasons in red.',
  args: {
    action: {
      ...restartAllAction,
      status: 'restartAllPartial',
      title: 'Restarted 10 of 12 sessions',
      notes: [
        {
          tone: 'error',
          text: 'example-a: The terminal pane is busy. · example-b: The terminal pane is busy.',
        },
        { tone: 'muted', text: '3 excluded · 1 unknown' },
      ],
      retryable: false,
    },
    form: 'row',
  },
}

export const RestartAllRequestFailed: Story = {
  name: 'Activity shows when the restart request fails.',
  args: {
    action: {
      ...restartAllAction,
      status: 'restartAllFailed',
      error: 'The restart request could not be completed.',
    },
    form: 'row',
  },
}

export const CancelAllRestartsInProgress: Story = {
  name: 'Activity shows that scheduled restarts are being canceled.',
  args: { action: cancelAllRestartsAction, form: 'row' },
}

export const CancelAllRestartsPartiallyFailed: Story = {
  name: 'Activity shows canceled restarts and the failed session reason.',
  args: {
    action: {
      ...cancelAllRestartsAction,
      status: 'cancelAllRestartsPartial',
      message: 'Canceled 1 scheduled restart · Failed 1',
      error: 'example-session: The session is unavailable.',
      retryable: false,
    },
    form: 'row',
  },
}

export const CancelAllRestartsRequestFailed: Story = {
  name: 'Activity shows when the cancellation request fails.',
  args: {
    action: {
      ...cancelAllRestartsAction,
      status: 'cancelAllRestartsFailed',
      error: 'The cancellation request could not be completed.',
    },
    form: 'row',
  },
}

const workTypeAction: AsyncAction = {
  id: 94,
  kind: 'work_type',
  sessionId: 'sample-session',
  sessionTitle: 'Example session',
  workTypeName: 'sample-role',
  status: 'settingWorkType',
  createdAt: 1_800_000_000_000,
}

export const WorkTypeUpdateInProgress: Story = {
  name: 'Activity shows a work type update in progress.',
  args: { action: workTypeAction, form: 'row' },
}

export const WorkTypeUpdateSucceeded: Story = {
  name: 'Activity confirms the work type was updated.',
  args: {
    action: { ...workTypeAction, status: 'workTypeSet' },
    form: 'row',
  },
}

export const WorkTypeUpdateFailed: Story = {
  name: 'Activity shows why the work type update failed.',
  args: {
    action: {
      ...workTypeAction,
      status: 'workTypeFailed',
      error: 'The selected work type is no longer available.',
    },
    form: 'row',
  },
}

export const WorkTypeClearInProgress: Story = {
  name: 'Activity shows a work type being cleared.',
  args: {
    action: {
      id: 95,
      kind: 'work_type',
      sessionId: 'sample-session',
      sessionTitle: 'Example session',
      status: 'settingWorkType',
      createdAt: 1_800_000_000_000,
    },
    form: 'row',
  },
}

const unresponsiveEditorAction: AsyncAction = {
  id: 96,
  kind: 'review_document',
  sessionId: 'sample-session',
  sessionTitle: 'Review the deployment plan',
  status: 'editorUnresponsive',
  reviewDocumentAction: 'Post comment',
  createdAt: 1_800_000_000_000,
}

export const UnresponsiveEditorLine: Story = {
  name: 'The conversation line offers to open the refused draft.',
  args: { action: unresponsiveEditorAction, form: 'line' },
}
