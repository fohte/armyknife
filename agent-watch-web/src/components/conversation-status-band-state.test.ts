import { expect, it } from 'vitest'

import {
  type ConversationStatusBandState,
  getConversationStatusBandState,
} from '#components/conversation-status-band-state'
import type {
  ReviewDocumentSummariesState,
  ReviewDocumentSummary,
} from '#components/review-document-summary'
import type { BackgroundTask, ChatItem, Session, UntilDoneTarget } from '#types'

const session: Session = {
  id: 'fixture-session',
  category: 'in_progress',
  isPaused: false,
  kind: null,
  title: 'Refresh the sample service',
  preview: null,
  elapsedSeconds: 31,
  unread: false,
  task: {
    id: 'fixture-task',
    number: 8,
    title: 'Refresh the sample service',
    priority: 2,
  },
  repo: 'sample-org/sample-repo',
  project: 'sample service',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}

const compactingStartedAt = '2030-05-02T14:13:00.000Z'
const compactionEstimateSeconds = 120

const backgroundTasks: readonly BackgroundTask[] = [
  {
    id: 'fixture-background-task',
    description: 'Check the sample build',
    elapsedSeconds: 42,
    kind: 'background_task',
  },
]

const question: ChatItem = {
  type: 'question',
  requestId: 'fixture-question-request',
  questions: [
    {
      header: 'Retry policy',
      question: 'Which retry interval should be used?',
      choices: [{ label: 'Short' }, { label: 'Long' }],
      multi_select: false,
      answer: null,
    },
  ],
}

const permission: ChatItem = {
  type: 'permission',
  requestId: 'fixture-permission-request',
  tool: 'exec',
  description: 'Run the sample check',
  command: 'cargo test --package sample',
}

function draft(
  id: string,
  kind: ReviewDocumentSummary['kind'],
  target: ReviewDocumentSummary['target'],
): ReviewDocumentSummary {
  return { id, kind, target, canSave: true, canFinish: true }
}

function newIssue(id: string, repository: string) {
  return draft(id, 'draft', { repository })
}

const issueComment = draft('fixture-review-document', 'issue_comment', {
  issueNumber: 1234,
})
const prDraft = draft('fixture-pr-draft', 'pr_draft', {
  repository: 'example/web-app',
  branch: 'feature/retry-limit',
})
const reviewReplies = draft('fixture-review-replies', 'review_replies', {
  repository: 'example/web-app',
  pullRequestNumber: 77,
})
const fileDraft = draft('fixture-file-draft', 'draft', {
  path: 'docs/notes.md',
})
const fourDrafts = [issueComment, prDraft, reviewReplies, fileDraft]

type StatusCase = {
  name: string
  input: {
    session: Session
    messages?: readonly ChatItem[]
    backgroundTasks?: readonly BackgroundTask[]
    reviewDocumentSummaries?: ReviewDocumentSummariesState | null
  }
  expected: ConversationStatusBandState | null
}

const statusCases: StatusCase[] = [
  {
    name: 'waiting category',
    input: {
      session: {
        ...session,
        category: 'waiting',
        activityStatus: 'waiting',
        waitingReason: 'Waiting for the build to finish',
      },
    },
    expected: { kind: 'waiting', detail: 'Waiting for the build to finish' },
  },
  {
    name: 'working',
    input: { session: { ...session, activityStatus: 'working' as const } },
    expected: { kind: 'working', detail: null },
  },
  {
    name: 'compacting',
    input: {
      session: {
        ...session,
        compactingStartedAt,
        compactionEstimateSeconds,
        activityStatus: 'working' as const,
      },
    },
    expected: {
      kind: 'compacting',
      detail: null,
      startedAt: compactingStartedAt,
      estimateSeconds: compactionEstimateSeconds,
    },
  },
  ...(
    [
      { category: 'waiting', kind: null, mark: 'waiting' },
      { category: 'needs_action', kind: 'Question', mark: 'needs-action' },
      { category: 'needs_action', kind: 'Error', mark: 'error' },
      { category: 'later', kind: null, mark: 'later' },
      { category: 'later', kind: 'Error', mark: 'error' },
      { category: 'done', kind: null, mark: 'done' },
    ] as const
  ).map(({ category, kind, mark }): StatusCase => ({
    name: `compacting while ${category} ${kind ?? ''}`,
    input: {
      session: {
        ...session,
        category,
        kind,
        compactingStartedAt,
        compactionEstimateSeconds,
        activityStatus: 'stopped' as const,
        waitingForBackgroundTasks: true,
      },
      messages: [question],
      backgroundTasks,
    },
    expected: {
      kind: 'compacting',
      detail: null,
      startedAt: compactingStartedAt,
      estimateSeconds: compactionEstimateSeconds,
      mark,
    },
  })),
  {
    name: 'background tasks',
    input: {
      session: {
        ...session,
        category: 'waiting' as const,
        activityStatus: 'stopped' as const,
        waitingForBackgroundTasks: true,
      },
      backgroundTasks,
    },
    expected: { kind: 'background-tasks', detail: 'Check the sample build' },
  },
  {
    name: 'crit review',
    input: {
      session: {
        ...session,
        category: 'needs_action',
        activityStatus: 'waiting' as const,
        isWaitingForCritReview: true,
        kind: 'Review',
        pullRequest: { number: 742, state: 'Open' },
        critUrl: 'https://crit.example.test/review/fixture',
      },
    },
    expected: { kind: 'crit-review', detail: 'crit · PR #742' },
  },
  {
    name: 'one draft review',
    input: {
      session: { ...session, reviewDocumentIds: [issueComment.id] },
      reviewDocumentSummaries: { status: 'ready', summaries: [issueComment] },
    },
    expected: { kind: 'draft-review', detail: 'Issue comment · #1234' },
  },
  {
    name: 'one draft while the list loads',
    input: {
      session: { ...session, reviewDocumentIds: [issueComment.id] },
    },
    expected: { kind: 'draft-review', detail: '1 draft' },
  },
  {
    name: 'four drafts while the list loads',
    input: {
      session: {
        ...session,
        reviewDocumentIds: fourDrafts.map((summary) => summary.id),
      },
    },
    expected: { kind: 'draft-review', detail: '4 drafts' },
  },
  {
    name: 'a draft opened after the list was loaded',
    input: {
      session: {
        ...session,
        reviewDocumentIds: [issueComment.id, prDraft.id],
      },
      reviewDocumentSummaries: { status: 'ready', summaries: [issueComment] },
    },
    expected: { kind: 'draft-review', detail: '2 drafts' },
  },
  {
    name: 'multiple drafts and Crit review',
    input: {
      session: {
        ...session,
        category: 'needs_action',
        activityStatus: 'waiting',
        isWaitingForCritReview: true,
        kind: 'Review',
        pullRequest: { number: 742, state: 'Open' },
        critUrl: 'https://crit.example.test/review/fixture',
        reviewDocumentIds: fourDrafts.map((summary) => summary.id),
      },
      reviewDocumentSummaries: { status: 'ready', summaries: fourDrafts },
    },
    expected: {
      kind: 'draft-review',
      detail:
        '4 drafts · Issue comment, PR draft, Review replies, Draft · crit · PR #742',
    },
  },
  {
    name: 'draft details unavailable',
    input: {
      session: {
        ...session,
        reviewDocumentIds: fourDrafts.map((summary) => summary.id),
      },
      reviewDocumentSummaries: {
        status: 'unavailable',
        error: 'fixture error',
      },
    },
    expected: {
      kind: 'draft-review',
      detail: '4 drafts · Draft details are unavailable',
    },
  },
  {
    name: 'crit review with pull requests',
    input: {
      session: {
        ...session,
        category: 'needs_action',
        activityStatus: 'waiting' as const,
        isWaitingForCritReview: true,
        kind: 'Review',
        pullRequests: [
          { number: 864, state: 'Open' },
          { number: 865, state: 'Open' },
        ],
        critUrl: 'https://crit.example.test/review/fixture',
      },
    },
    expected: { kind: 'crit-review', detail: 'crit · PR #864' },
  },
  ...(['Todo', 'Proposal'] as const).map((kind): StatusCase => ({
    name: `crit review with ${kind} kind`,
    input: {
      session: {
        ...session,
        category: 'needs_action' as const,
        activityStatus: 'waiting' as const,
        isWaitingForCritReview: true,
        kind,
        critUrl: 'https://crit.example.test/review/fixture',
      },
    },
    expected: { kind: 'crit-review', detail: 'crit' },
  })),
  {
    name: 'registered Crit review',
    input: {
      session: {
        ...session,
        category: 'needs_action',
        activityStatus: 'stopped' as const,
        isWaitingForCritReview: true,
        kind: 'Review',
        webUis: [
          {
            name: 'crit',
            url: 'https://crit.example.test/review/fixture',
          },
        ],
      },
    },
    expected: { kind: 'crit-review', detail: 'crit' },
  },
  {
    name: 'crit already replied while todo remains',
    input: {
      session: {
        ...session,
        category: 'needs_action',
        activityStatus: 'working' as const,
        isWaitingForCritReview: false,
        kind: 'Todo',
        preview: 'Check the sample page',
        critUrl: 'https://crit.example.test/review/fixture',
      },
    },
    expected: { kind: 'todo', detail: 'Check the sample page' },
  },
  ...(
    [
      { kind: 'Proposal', band: 'proposal' },
      { kind: 'Todo', band: 'todo' },
      { kind: 'Stopped', band: 'stopped' },
      { kind: null, band: 'stopped' },
      { kind: 'Error', band: 'error' },
      { kind: 'Plan', band: 'plan' },
      { kind: 'Review', band: 'stopped-review' },
      { kind: 'Question', band: 'question' },
      { kind: 'Approve', band: 'permission' },
    ] as const
  ).map(({ kind, band }): StatusCase => ({
    name: `${kind ?? 'no'} kind waiting for the user`,
    input: {
      session: {
        ...session,
        category: 'needs_action',
        activityStatus: 'stopped',
        kind,
        preview: 'Sample preview',
      },
    },
    expected: { kind: band, detail: 'Sample preview' },
  })),
  ...(
    [
      { kind: 'Question', band: 'question' },
      { kind: 'Approve', band: 'permission' },
      { kind: 'Plan', band: 'plan' },
    ] as const
  ).map(({ kind, band }): StatusCase => ({
    name: `${kind} without its card, with a draft and a Crit review`,
    input: {
      session: {
        ...session,
        category: 'needs_action',
        kind,
        preview: 'Sample preview',
        isWaitingForCritReview: true,
        reviewDocumentIds: [issueComment.id],
        critUrl: 'https://crit.example.test/review/fixture',
      },
    },
    expected: { kind: band, detail: 'Sample preview' },
  })),
  ...[
    { name: 'a permission card', messages: [permission] },
    { name: 'a question card', messages: [question] },
  ].map(({ name, messages }): StatusCase => ({
    name: `Plan with ${name}`,
    input: {
      session: {
        ...session,
        category: 'needs_action',
        kind: 'Plan',
        preview: 'Sample preview',
      },
      messages,
    },
    expected: { kind: 'plan', detail: 'Sample preview' },
  })),
  {
    name: 'Later after an error',
    input: {
      session: {
        ...session,
        category: 'later',
        activityStatus: 'stopped',
        kind: 'Error',
        preview: 'Sample preview',
      },
      backgroundTasks,
    },
    expected: { kind: 'later', detail: 'Sample preview', mark: 'error' },
  },
  {
    name: 'Later with nothing left running',
    input: {
      session: { ...session, category: 'later', activityStatus: 'stopped' },
    },
    expected: null,
  },
  {
    name: 'Later waiting on background work before the tasks are listed',
    input: {
      session: {
        ...session,
        category: 'later',
        activityStatus: 'stopped',
        waitingForBackgroundTasks: true,
        preview: 'Sample preview',
      },
    },
    expected: { kind: 'later', detail: 'Sample preview' },
  },
  {
    name: 'Later with a task left and no background wait',
    input: {
      session: {
        ...session,
        category: 'later',
        activityStatus: 'stopped',
        preview: 'Sample preview',
      },
      backgroundTasks,
    },
    expected: { kind: 'later', detail: 'Sample preview' },
  },
  {
    name: 'empty Crit URL',
    input: {
      session: {
        ...session,
        category: 'needs_action',
        activityStatus: 'stopped' as const,
        kind: 'Review',
        critUrl: '',
      },
    },
    expected: { kind: 'stopped-review', detail: null },
  },
  {
    name: 'question',
    input: {
      session: { ...session, category: 'needs_action', kind: 'Question' },
      messages: [question],
    },
    expected: {
      kind: 'question',
      detail: 'Which retry interval should be used?',
    },
  },
  {
    name: 'question with a draft',
    input: {
      session: {
        ...session,
        category: 'needs_action',
        kind: 'Question',
        reviewDocumentIds: [issueComment.id],
      },
      messages: [question],
    },
    expected: {
      kind: 'question',
      detail: 'Which retry interval should be used?',
    },
  },
  {
    name: 'permission',
    input: {
      session: { ...session, category: 'needs_action', kind: 'Approve' },
      messages: [permission],
    },
    expected: {
      kind: 'permission',
      detail: 'Bash  cargo test --package sample',
    },
  },
  {
    name: 'permission with a draft',
    input: {
      session: {
        ...session,
        category: 'needs_action',
        kind: 'Approve',
        reviewDocumentIds: [issueComment.id],
      },
      messages: [permission],
    },
    expected: {
      kind: 'permission',
      detail: 'Bash  cargo test --package sample',
    },
  },
  {
    name: 'other wait',
    input: {
      session: {
        ...session,
        category: 'waiting',
        activityStatus: 'waiting' as const,
        waitingReason: 'Waiting for a sample check',
      },
    },
    expected: { kind: 'waiting', detail: 'Waiting for a sample check' },
  },
]

it.each(statusCases)(
  'maps $name to its status band state',
  ({ input, expected }) => {
    expect(
      getConversationStatusBandState({
        session: input.session,
        messages: input.messages ?? [],
        backgroundTasks: input.backgroundTasks ?? [],
        reviewDocumentSummaries: input.reviewDocumentSummaries ?? null,
      }),
    ).toEqual(expected)
  },
)

it.each([
  {
    name: 'a PR draft',
    drafts: [prDraft],
    detail: 'PR draft · feature/retry-limit',
  },
  {
    name: 'review replies',
    drafts: [reviewReplies],
    detail: 'Review replies · PR #77',
  },
  {
    name: 'a new issue',
    drafts: [newIssue('fixture-new-issue', 'example/web-app')],
    detail: 'New issue · example/web-app',
  },
  { name: 'a file draft', drafts: [fileDraft], detail: 'Draft · notes.md' },
  {
    name: 'a PR draft without a target',
    drafts: [draft('fixture-pr-draft', 'pr_draft', {})],
    detail: 'PR draft',
  },
  {
    name: 'review replies without a PR number',
    drafts: [draft('fixture-review-replies', 'review_replies', {})],
    detail: 'Review replies',
  },
  {
    name: 'a file draft without a path',
    drafts: [draft('fixture-file-draft', 'draft', {})],
    detail: 'Draft',
  },
  {
    name: 'drafts of a repeated kind',
    drafts: [
      issueComment,
      prDraft,
      draft('fixture-second-comment', 'issue_comment', { issueNumber: 5 }),
    ],
    detail: '3 drafts · Issue comment, PR draft',
  },
  {
    name: 'new issues of one repository',
    drafts: [
      newIssue('fixture-new-issue-a', 'example/web-app'),
      newIssue('fixture-new-issue-b', 'example/web-app'),
    ],
    detail: '2 new issues · example/web-app',
  },
  {
    name: 'new issues of different repositories',
    drafts: [
      newIssue('fixture-new-issue-a', 'example/web-app'),
      newIssue('fixture-new-issue-b', 'example/api'),
    ],
    detail: '2 drafts · New issue',
  },
  {
    name: 'a new issue next to a PR draft of its repository',
    drafts: [newIssue('fixture-new-issue', 'example/web-app'), prDraft],
    detail: '2 drafts · New issue, PR draft',
  },
])('describes $name in the draft review band', ({ drafts, detail }) => {
  expect(
    getConversationStatusBandState({
      session: {
        ...session,
        reviewDocumentIds: drafts.map((summary) => summary.id),
      },
      messages: [],
      backgroundTasks: [],
      reviewDocumentSummaries: { status: 'ready', summaries: drafts },
    }),
  ).toEqual({ kind: 'draft-review', detail })
})

it('shows an active tool while the session is working and marked as compacting', () => {
  expect(
    getConversationStatusBandState({
      session: {
        ...session,
        activityStatus: 'working',
        compactingStartedAt,
      },
      messages: [],
      backgroundTasks: [],
      activeTool: { tool: 'Bash', target: 'cargo test --package sample' },
    }),
  ).toEqual({ kind: 'working', detail: null })
})

it('omits the estimate when the session has no compaction history', () => {
  expect(
    getConversationStatusBandState({
      session: { ...session, compactingStartedAt },
      messages: [],
      backgroundTasks: [],
    }),
  ).toEqual({
    kind: 'compacting',
    detail: null,
    startedAt: compactingStartedAt,
  })
})

const rest = {
  since: '2030-05-02T14:02:00.000Z',
  until: '2030-05-02T14:32:00.000Z',
}
const restingTool = { tool: 'sleep', rest }
const restingState: ConversationStatusBandState = {
  kind: 'resting',
  detail: null,
  rest,
}

it.each([
  {
    name: 'a running turn that rests',
    overrides: {},
    activeTool: restingTool,
    expected: restingState,
  },
  {
    name: 'a resting turn marked as compacting',
    overrides: { compactingStartedAt },
    activeTool: restingTool,
    expected: restingState,
  },
  {
    name: 'a resting turn with a draft to review',
    overrides: { reviewDocumentIds: [issueComment.id] },
    activeTool: restingTool,
    expected: { kind: 'draft-review', detail: '1 draft' },
  },
  {
    name: 'a turn that runs a tool after its rest',
    overrides: {},
    activeTool: { tool: 'exec' },
    expected: { kind: 'working', detail: null },
  },
  {
    name: 'a stopped session with a rest left behind',
    overrides: { category: 'needs_action' as const },
    activeTool: restingTool,
    expected: { kind: 'stopped', detail: null },
  },
  {
    name: 'a done session with a rest left behind',
    overrides: { category: 'done' as const },
    activeTool: restingTool,
    expected: null,
  },
])('selects the band of $name', ({ overrides, activeTool, expected }) => {
  expect(
    getConversationStatusBandState({
      session: { ...session, ...overrides },
      messages: [],
      backgroundTasks: [],
      activeTool,
    }),
  ).toEqual(expected)
})

it('keeps draft review primary while an active tool is marked as compacting', () => {
  expect(
    getConversationStatusBandState({
      session: {
        ...session,
        activityStatus: 'working',
        compactingStartedAt,
        reviewDocumentIds: [issueComment.id],
      },
      messages: [],
      backgroundTasks: [],
      activeTool: { tool: 'Bash', target: 'cargo test --package sample' },
      reviewDocumentSummaries: { status: 'ready', summaries: [issueComment] },
    }),
  ).toEqual({ kind: 'draft-review', detail: 'Issue comment · #1234' })
})

it('keeps Crit review primary while background tasks continue', () => {
  expect(
    getConversationStatusBandState({
      session: {
        ...session,
        category: 'needs_action',
        activityStatus: 'waiting',
        isWaitingForCritReview: true,
        kind: 'Review',
        pullRequest: { number: 742, state: 'Open' },
        critUrl: 'https://crit.example.test/review/fixture',
      },
      messages: [],
      backgroundTasks,
    }),
  ).toEqual({ kind: 'crit-review', detail: 'crit · PR #742' })
})

it('shows a pending question before the Crit review', () => {
  expect(
    getConversationStatusBandState({
      session: {
        ...session,
        category: 'needs_action',
        isWaitingForCritReview: true,
        kind: 'Todo',
        critUrl: 'https://crit.example.test/review/fixture',
      },
      messages: [question],
      backgroundTasks: [],
    }),
  ).toEqual({
    kind: 'question',
    detail: 'Which retry interval should be used?',
  })
})

it('shows a pending permission before the Crit review', () => {
  expect(
    getConversationStatusBandState({
      session: {
        ...session,
        category: 'needs_action',
        isWaitingForCritReview: true,
        kind: 'Todo',
        critUrl: 'https://crit.example.test/review/fixture',
      },
      messages: [
        {
          type: 'permission',
          requestId: 'fixture-permission-request',
          tool: 'exec',
          description: 'Run the sample check',
          command: 'cargo test --package sample',
        } satisfies ChatItem,
      ],
      backgroundTasks: [],
    }),
  ).toEqual({ kind: 'permission', detail: 'Bash  cargo test --package sample' })
})

it('ignores stale unanswered questions while the session waits for a Crit review', () => {
  expect(
    getConversationStatusBandState({
      session: {
        ...session,
        category: 'needs_action',
        isWaitingForCritReview: true,
        kind: 'Review',
        critUrl: 'https://crit.example.test/review/fixture',
      },
      messages: [{ ...question, cancelled: true }],
      backgroundTasks: [],
    }),
  ).toEqual({ kind: 'crit-review', detail: 'crit' })
})

const waitTarget: UntilDoneTarget = {
  id: 'fixture-pull-request',
  kind: 'github_pull_request',
  reference: 'https://github.com/example/service/pull/12',
  title: 'Bundle the sample retries',
  url: 'https://github.com/example/service/pull/12',
  state: 'waiting',
  condition: 'approved',
}
const doneTarget: UntilDoneTarget = { ...waitTarget, state: 'resolved' }

it.each([
  { name: 'one pending target', targets: [waitTarget], shown: true },
  { name: 'only done targets', targets: [doneTarget], shown: true },
  {
    name: 'a failed target',
    targets: [{ ...waitTarget, state: 'failed' as const }],
    shown: true,
  },
  {
    name: 'an issue',
    targets: [{ ...waitTarget, kind: 'github_issue' as const }],
    shown: true,
  },
  { name: 'no target', targets: [], shown: false },
])('maps a wait with $name to its band', ({ targets, shown }) => {
  expect(
    getConversationStatusBandState({
      session: {
        ...session,
        category: 'waiting',
        activityStatus: 'waiting',
        waitingReason: 'Waiting for a sample check',
        agentWait: { targets },
      },
      messages: [],
      backgroundTasks: [],
    }),
  ).toEqual({
    kind: 'waiting',
    detail: 'Waiting for a sample check',
    ...(shown ? { targets } : {}),
  })
})

it.each([
  {
    name: 'targets',
    category: 'waiting' as const,
    targets: [waitTarget],
    expected: {
      kind: 'waiting',
      detail: 'Waiting for a sample check',
      targets: [waitTarget],
    },
  },
  {
    name: 'no target',
    category: 'waiting' as const,
    targets: [],
    expected: { kind: 'waiting', detail: 'Waiting for a sample check' },
  },
  {
    name: 'neither a target nor a reason',
    category: 'waiting' as const,
    targets: [],
    waitingReason: null,
    expected: { kind: 'waiting', detail: null },
  },
  {
    name: 'no registered wait',
    category: 'waiting' as const,
    activityStatus: 'stopped' as const,
    targets: [],
    waitingReason: null,
    expected: { kind: 'background-tasks', detail: 'Check the sample build' },
  },
  {
    name: 'targets on a Later session',
    category: 'later' as const,
    targets: [waitTarget],
    expected: { kind: 'later', detail: 'Waiting for a sample check' },
  },
  {
    name: 'no target on a Later session',
    category: 'later' as const,
    targets: [],
    expected: { kind: 'later', detail: 'Waiting for a sample check' },
  },
])(
  'maps a wait with $name and running background tasks to its band',
  ({
    category,
    activityStatus = 'waiting' as const,
    targets,
    waitingReason = 'Waiting for a sample check',
    expected,
  }) => {
    expect(
      getConversationStatusBandState({
        session: {
          ...session,
          category,
          activityStatus,
          waitingForBackgroundTasks: true,
          waitingReason,
          agentWait: { targets },
        },
        messages: [],
        backgroundTasks,
      }),
    ).toEqual(expected)
  },
)
