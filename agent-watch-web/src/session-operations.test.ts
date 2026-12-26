import { afterEach, expect, it, vi } from 'vitest'

import {
  applyConversationOperation,
  applySessionOperation,
  createSessionOperation,
  isConversationOperationConfirmed,
  isSessionOperationConfirmed,
  requiresStateConfirmation,
  type SessionOperation,
  type SessionOperationError,
  sessionOperationKey,
  submitSessionOperation,
} from '#session-operations'
import type {
  ChatItem,
  ConversationResponse,
  PendingCard,
  Session,
  SessionActions,
} from '#types'

const session: Session = {
  id: 'test-session',
  category: 'needs_action',
  isPaused: false,
  kind: null,
  title: 'Sample task',
  preview: null,
  elapsedSeconds: 0,
  unread: false,
  task: { id: 'task-old', number: 1, title: 'Old task', priority: null },
  tasks: [
    { id: 'task-old', number: 1, title: 'Old task', priority: null },
    { id: 'task-new', number: 2, title: 'New task', priority: null },
  ],
  repo: 'sample/repository',
  project: 'Sample project',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}

const questionMessage: Extract<ChatItem, { type: 'question' }> = {
  type: 'question',
  requestId: 'question-request',
  questions: [
    {
      question: 'Choose an option',
      choices: [],
      multi_select: false,
      answer: null,
    },
  ],
}
const proposalMessage: Extract<ChatItem, { type: 'proposal' }> = {
  type: 'proposal',
  seq: 3,
  title: 'Proposal',
  summary: null,
  options: [],
  answer: null,
  resolved: false,
  resolution: null,
  comment: null,
}
const todoMessage: Extract<ChatItem, { type: 'todo' }> = {
  type: 'todo',
  seq: 4,
  title: 'Todo',
  detail: null,
  completed: false,
  resolution: null,
  comment: null,
}
const deniedMessage: Extract<ChatItem, { type: 'permission_denied' }> = {
  type: 'permission_denied',
  seq: 5,
  tool: 'Shell',
  inputSummary: 'run command',
  reason: null,
  retryable: true,
  resolved: false,
  resolution: null,
}
const conversation: ConversationResponse = {
  messages: [questionMessage, proposalMessage, todoMessage, deniedMessage],
  backgroundTasks: [],
  start: 0,
  total: 4,
  hasUnansweredProposal: true,
  activeQuestionIndex: 0,
}
const messageBeforeTrailingItems: Extract<ChatItem, { type: 'assistant' }> = {
  type: 'assistant',
  text: 'Before the user message.',
}
const conversationWithTrailingItems: ConversationResponse = {
  ...conversation,
  messages: [messageBeforeTrailingItems, todoMessage, deniedMessage],
  total: 3,
  hasUnansweredProposal: false,
  activeQuestionIndex: null,
}

const requests: {
  name: string
  operation: SessionOperation
  path: string
  body?: object
  response?: unknown
}[] = [
  {
    name: 'star session',
    operation: { type: 'today', sessionId: 'test-session', isToday: true },
    path: 'today',
    body: { isToday: true },
  },
  {
    name: 'move session later',
    operation: {
      type: 'later',
      sessionId: 'test-session',
      preset: 'tomorrow',
      expectedDeadline: '2030-01-02T09:00:00Z',
    },
    path: 'later',
    body: {
      preset: 'tomorrow',
      expectedDeadline: '2030-01-02T09:00:00Z',
    },
  },
  {
    name: 'wait for selected blockers before returning a session',
    operation: {
      type: 'later_until_done',
      sessionId: 'test-session',
      targets: [
        'task-dependency',
        'https://github.com/example-org/sample-repository/pull/23',
      ],
    },
    path: 'later',
    body: {
      preset: 'until_done',
      targets: [
        'task-dependency',
        'https://github.com/example-org/sample-repository/pull/23',
      ],
    },
  },
  {
    name: 'return session now',
    operation: { type: 'back_now', sessionId: 'test-session' },
    path: 'later',
    body: { preset: 'back_now' },
  },
  {
    name: 'close session',
    operation: {
      type: 'close',
      sessionId: 'test-session',
      keepWorktree: false,
    },
    path: 'close',
    body: { keepWorktree: false },
  },
  {
    name: 'keep child sessions running while closing a parent',
    operation: {
      type: 'close',
      sessionId: 'test-session',
      keepWorktree: false,
      closeChildren: false,
    },
    path: 'close',
    body: { keepWorktree: false, closeChildren: false },
  },
  {
    name: 'discard a confirmed worktree snapshot while closing a session',
    operation: {
      type: 'close',
      sessionId: 'test-session',
      keepWorktree: false,
      stopAndClose: true,
      discard: {
        'test-session': {
          path: '/workspace/sample-worktree',
          branch: 'feature/sample-change',
          changes: [{ status: 'M', path: 'src/sample.ts' }],
          commits: ['sample-sha'],
        },
      },
    },
    path: 'close',
    body: {
      keepWorktree: false,
      stopAndClose: true,
      discard: {
        'test-session': {
          path: '/workspace/sample-worktree',
          branch: 'feature/sample-change',
          changes: [{ status: 'M', path: 'src/sample.ts' }],
          commits: ['sample-sha'],
        },
      },
    },
  },
  {
    name: 'focus terminal',
    operation: { type: 'focus', sessionId: 'test-session' },
    path: 'focus',
  },
  {
    name: 'resume session',
    operation: { type: 'resume', sessionId: 'test-session' },
    path: 'resume',
  },
  {
    name: 'restart session',
    operation: { type: 'restart', sessionId: 'test-session' },
    path: 'restart',
  },
  {
    name: 'restart session when idle',
    operation: {
      type: 'restart',
      sessionId: 'test-session',
      mode: 'whenIdle',
    },
    path: 'restart',
    body: { mode: 'whenIdle' },
  },
  {
    name: 'cancel a pending restart',
    operation: { type: 'restart_cancel', sessionId: 'test-session' },
    path: 'restart/cancel',
  },
  {
    name: 'retry a stuck session resume',
    operation: { type: 'resume_retry', sessionId: 'test-session' },
    path: 'resume/retry',
  },
  {
    name: 'interrupt session',
    operation: { type: 'interrupt', sessionId: 'test-session' },
    path: 'interrupt',
  },
  {
    name: 'set session title',
    operation: {
      type: 'title',
      sessionId: 'test-session',
      title: 'A clearer title',
    },
    path: 'title',
    body: { title: 'A clearer title' },
  },
  {
    name: 'send message',
    operation: {
      type: 'message',
      sessionId: 'test-session',
      content: 'A message',
      queuedPromptId: '11111111-1111-4111-8111-111111111111',
    },
    path: 'messages',
    body: {
      content: 'A message',
      messageId: '11111111-1111-4111-8111-111111111111',
    },
    response: {
      ok: true,
      queuedPromptId: '11111111-1111-4111-8111-111111111111',
    },
  },
  {
    name: 'send message when idle',
    operation: {
      type: 'message',
      sessionId: 'test-session',
      content: 'A message',
      queuedPromptId: '11111111-1111-4111-8111-111111111111',
      whenIdle: true,
    },
    path: 'messages',
    body: {
      content: 'A message',
      messageId: '11111111-1111-4111-8111-111111111111',
      whenIdle: true,
    },
    response: {
      ok: true,
      queuedPromptId: '11111111-1111-4111-8111-111111111111',
    },
  },
  {
    name: 'preview agent commands',
    operation: {
      type: 'command_preview',
      sessionId: 'test-session',
      messageText: 'Run `! printf safe`.',
      commands: ['printf safe'],
    },
    path: 'commands/preview',
    body: {
      messageText: 'Run `! printf safe`.',
      commands: ['printf safe'],
    },
    response: { cwd: '/workspace/example' },
  },
  {
    name: 'execute agent commands',
    operation: {
      type: 'command_execute',
      sessionId: 'test-session',
      messageText: 'Run `! printf safe`.',
      commands: ['printf safe'],
    },
    path: 'commands/execute',
    body: {
      messageText: 'Run `! printf safe`.',
      commands: ['printf safe'],
    },
    response: { runId: 'run-1' },
  },
  {
    name: 'answer question',
    operation: {
      type: 'answer',
      sessionId: 'test-session',
      requestId: 'question-request',
      answers: { 'Choose an option': 'Option A' },
    },
    path: 'answer',
    body: {
      requestId: 'question-request',
      answers: { 'Choose an option': 'Option A' },
    },
  },
  {
    name: 'skip question',
    operation: {
      type: 'answer',
      sessionId: 'test-session',
      requestId: 'question-request',
      skip: true,
    },
    path: 'answer',
    body: { requestId: 'question-request', skip: true },
  },
  {
    name: 'answer proposal',
    operation: {
      type: 'proposal_answer',
      sessionId: 'test-session',
      seq: 3,
      choice: 0,
      comment: null,
      expectedBody: {
        title: 'Choose a format',
        summary: null,
        options: [
          {
            label: 'Compact',
            description: null,
            pros: [],
            cons: [],
            recommended: false,
          },
          {
            label: 'Readable',
            description: null,
            pros: [],
            cons: [],
            recommended: false,
          },
        ],
      },
    },
    path: 'proposals/3/answer',
    body: {
      choice: 0,
      comment: null,
      expectedBody: {
        title: 'Choose a format',
        summary: null,
        options: [
          {
            label: 'Compact',
            description: null,
            pros: [],
            cons: [],
            recommended: false,
          },
          {
            label: 'Readable',
            description: null,
            pros: [],
            cons: [],
            recommended: false,
          },
        ],
      },
    },
  },
  {
    name: 'answer proposal with an attachment',
    operation: {
      type: 'proposal_answer',
      sessionId: 'test-session',
      seq: 3,
      choice: 0,
      comment: null,
      attachments: [
        {
          name: 'sample.png',
          mimeType: 'image/png',
          size: 5,
          data: 'aW1hZ2U=',
        },
      ],
    },
    path: 'proposals/3/answer',
    body: {
      choice: 0,
      comment: null,
      attachments: [
        {
          name: 'sample.png',
          mimeType: 'image/png',
          size: 5,
          data: 'aW1hZ2U=',
        },
      ],
    },
  },
  {
    name: 'complete todo',
    operation: {
      type: 'todo_resolve',
      sessionId: 'test-session',
      seq: 4,
      resolution: 'completed',
      comment: 'Done',
      expectedTitle: 'Check the page',
      expectedDetail: null,
    },
    path: 'todos/4/resolve',
    body: {
      resolution: 'completed',
      comment: 'Done',
      expectedTitle: 'Check the page',
      expectedDetail: null,
    },
  },
  {
    name: 'resolve todo with an attachment',
    operation: {
      type: 'todo_resolve',
      sessionId: 'test-session',
      seq: 4,
      resolution: 'completed',
      comment: 'Done',
      attachments: [
        {
          name: 'sample.png',
          mimeType: 'image/png',
          size: 5,
          data: 'aW1hZ2U=',
        },
      ],
    },
    path: 'todos/4/resolve',
    body: {
      resolution: 'completed',
      comment: 'Done',
      attachments: [
        {
          name: 'sample.png',
          mimeType: 'image/png',
          size: 5,
          data: 'aW1hZ2U=',
        },
      ],
    },
  },
  {
    name: 'reject todo',
    operation: {
      type: 'todo_resolve',
      sessionId: 'test-session',
      seq: 4,
      resolution: 'rejected',
      comment: 'Not needed',
    },
    path: 'todos/4/resolve',
    body: { resolution: 'rejected', comment: 'Not needed' },
  },
  {
    name: 'approve permission',
    operation: {
      type: 'permission',
      sessionId: 'test-session',
      action: 'approve',
      requestId: 'permission-request',
    },
    path: 'permission/approve',
    body: { requestId: 'permission-request' },
  },
  {
    name: 'reject permission',
    operation: {
      type: 'permission',
      sessionId: 'test-session',
      action: 'reject',
      requestId: 'permission-request',
    },
    path: 'permission/reject',
    body: { requestId: 'permission-request' },
  },
  {
    name: 'retry denied permission',
    operation: { type: 'permission_retry', sessionId: 'test-session', seq: 5 },
    path: 'permission-denials/5/retry',
  },
  {
    name: 'dismiss denied permission',
    operation: {
      type: 'permission_dismiss',
      sessionId: 'test-session',
      seq: 5,
    },
    path: 'permission-denials/5/dismiss',
  },
  {
    name: 'change primary task',
    operation: {
      type: 'primary_task',
      sessionId: 'test-session',
      taskId: 'task-new',
    },
    path: 'primary-task',
    body: { taskId: 'task-new' },
  },
  {
    name: 'save review document',
    operation: {
      type: 'review_document_save',
      sessionId: 'test-session',
      id: 'fixture-review',
      revision: 'fixture-revision',
      frontmatter: { title: 'Fixture title' },
      body: 'Fixture body',
    },
    path: 'review-document/save',
    body: {
      id: 'fixture-review',
      revision: 'fixture-revision',
      frontmatter: { title: 'Fixture title' },
      body: 'Fixture body',
    },
    response: { success: true, revision: 'next-fixture-revision' },
  },
  {
    name: 'finish review document',
    operation: {
      type: 'review_document_finish',
      sessionId: 'test-session',
      id: 'fixture-review',
      revision: 'fixture-revision',
      frontmatter: { title: 'Fixture title' },
      body: 'Fixture body',
    },
    path: 'review-document/finish',
    body: {
      id: 'fixture-review',
      revision: 'fixture-revision',
      frontmatter: { title: 'Fixture title' },
      body: 'Fixture body',
    },
    response: { success: true, revision: 'next-fixture-revision' },
  },
  {
    name: 'finish review document discarding the unresponsive editor',
    operation: {
      type: 'review_document_finish',
      sessionId: 'test-session',
      id: 'fixture-review',
      revision: 'fixture-revision',
      frontmatter: { title: 'Fixture title' },
      body: 'Fixture body',
      discardUnresponsiveEditor: true,
    },
    path: 'review-document/finish',
    body: {
      id: 'fixture-review',
      revision: 'fixture-revision',
      frontmatter: { title: 'Fixture title' },
      body: 'Fixture body',
      discardUnresponsiveEditor: true,
    },
    response: { success: true, revision: 'next-fixture-revision' },
  },
  {
    name: 'post a comment discarding the unresponsive editor',
    operation: {
      type: 'review_document_action',
      sessionId: 'test-session',
      id: 'fixture-review',
      revision: 'fixture-revision',
      frontmatter: { submit: false },
      body: 'Fixture comment',
      action: 'post_comment',
      discardUnresponsiveEditor: true,
    },
    path: 'review-document/action',
    body: {
      id: 'fixture-review',
      revision: 'fixture-revision',
      frontmatter: { submit: false },
      body: 'Fixture comment',
      action: 'post_comment',
      discardUnresponsiveEditor: true,
    },
    response: { success: true, revision: 'next-fixture-revision' },
  },
  {
    name: 'post an approved review comment',
    operation: {
      type: 'review_document_action',
      sessionId: 'test-session',
      id: 'fixture-review',
      revision: 'fixture-revision',
      frontmatter: { submit: false },
      body: 'Fixture comment',
      action: 'post_comment',
    },
    path: 'review-document/action',
    body: {
      id: 'fixture-review',
      revision: 'fixture-revision',
      frontmatter: { submit: false },
      body: 'Fixture comment',
      action: 'post_comment',
    },
    response: { success: true, revision: 'next-fixture-revision' },
  },
  {
    name: 'submit a review document for its displayed PR',
    operation: {
      type: 'review_document_action',
      sessionId: 'test-session',
      id: 'fixture-review',
      revision: 'fixture-revision',
      frontmatter: { steps: { submit: false } },
      body: 'Fixture PR body',
      action: 'create_pr',
      expectedPullRequestTarget: { kind: 'existing', number: 318 },
    },
    path: 'review-document/action',
    body: {
      id: 'fixture-review',
      revision: 'fixture-revision',
      frontmatter: { steps: { submit: false } },
      body: 'Fixture PR body',
      action: 'create_pr',
      expectedPullRequestTarget: { kind: 'existing', number: 318 },
    },
    response: { success: true, revision: 'next-fixture-revision' },
  },
  {
    name: 'merge pull request',
    operation: {
      type: 'merge',
      sessionId: 'test-session',
      number: 9,
      owner: 'sample-owner',
      repo: 'sample-repository',
      expectedHeadSha: 'sample-sha',
    },
    path: 'pull-requests/9/merge',
    body: {
      owner: 'sample-owner',
      repo: 'sample-repository',
      expectedHeadSha: 'sample-sha',
    },
    response: { result: 'merged' },
  },
  {
    name: 'rewind conversation',
    operation: {
      type: 'rewind',
      sessionId: 'test-session',
      messageId: 'fixture-user-message',
      mode: 'conversation',
    },
    path: 'rewind',
    body: { messageId: 'fixture-user-message', mode: 'conversation' },
    response: { sessionId: 'fixture-rewound-session' },
  },
]

afterEach(() => {
  vi.unstubAllGlobals()
})

const operationFactories: [
  string,
  string,
  Record<string, unknown>,
  SessionOperation,
][] = [
  [
    'Starred',
    'today',
    { isToday: true },
    { type: 'today', sessionId: session.id, isToday: true },
  ],
  [
    'Later',
    'later',
    { preset: 'tomorrow', expectedDeadline: '2030-01-02T09:00:00Z' },
    {
      type: 'later',
      sessionId: session.id,
      preset: 'tomorrow',
      expectedDeadline: '2030-01-02T09:00:00Z',
    },
  ],
  [
    'Later until done',
    'later',
    {
      preset: 'until_done',
      targets: [
        'task-dependency',
        'https://github.com/example-org/sample-repository/pull/23',
      ],
    },
    {
      type: 'later_until_done',
      sessionId: session.id,
      targets: [
        'task-dependency',
        'https://github.com/example-org/sample-repository/pull/23',
      ],
    },
  ],
  [
    'Back now',
    'later',
    { preset: 'back_now' },
    { type: 'back_now', sessionId: session.id },
  ],
  [
    'close',
    'close',
    { keepWorktree: false },
    { type: 'close', sessionId: session.id, keepWorktree: false },
  ],
  ['terminal focus', 'focus', {}, { type: 'focus', sessionId: session.id }],
  ['resume', 'resume', {}, { type: 'resume', sessionId: session.id }],
  ['restart', 'restart', {}, { type: 'restart', sessionId: session.id }],
  [
    'restart when idle',
    'restart',
    { mode: 'whenIdle' },
    { type: 'restart', sessionId: session.id, mode: 'whenIdle' },
  ],
  [
    'cancel restart',
    'restart/cancel',
    {},
    { type: 'restart_cancel', sessionId: session.id },
  ],
  [
    'retry resume',
    'resume/retry',
    {},
    { type: 'resume_retry', sessionId: session.id },
  ],
  ['interrupt', 'interrupt', {}, { type: 'interrupt', sessionId: session.id }],
  [
    'title change',
    'title',
    { title: 'A clearer title' },
    { type: 'title', sessionId: session.id, title: 'A clearer title' },
  ],
  [
    'message',
    'messages',
    {
      content: 'A message',
      _queuedPromptId: '11111111-1111-4111-8111-111111111111',
      _messageCountBefore: 2,
      _operationId: 'message-fixture',
    },
    {
      type: 'message',
      sessionId: session.id,
      operationId: 'message-fixture',
      content: 'A message',
      queuedPromptId: '11111111-1111-4111-8111-111111111111',
      messageCountBefore: 2,
    },
  ],
  [
    'command preview',
    'commands/preview',
    { messageText: 'Run `! printf safe`.', commands: ['printf safe'] },
    {
      type: 'command_preview',
      sessionId: session.id,
      messageText: 'Run `! printf safe`.',
      commands: ['printf safe'],
    },
  ],
  [
    'command execution',
    'commands/execute',
    { messageText: 'Run `! printf safe`.', commands: ['printf safe'] },
    {
      type: 'command_execute',
      sessionId: session.id,
      messageText: 'Run `! printf safe`.',
      commands: ['printf safe'],
    },
  ],
  [
    'question answer',
    'answer',
    {
      requestId: 'question-request',
      answers: { 'Choose an option': 'Option A' },
    },
    {
      type: 'answer',
      sessionId: session.id,
      requestId: 'question-request',
      answers: { 'Choose an option': 'Option A' },
    },
  ],
  [
    'question skip',
    'answer',
    { requestId: 'question-request', skip: true },
    {
      type: 'answer',
      sessionId: session.id,
      requestId: 'question-request',
      skip: true,
    },
  ],
  [
    'proposal answer',
    'proposals/3/answer',
    { choice: 0, comment: null },
    {
      type: 'proposal_answer',
      sessionId: session.id,
      seq: 3,
      choice: 0,
      comment: null,
    },
  ],
  [
    'todo completion',
    'todos/4/resolve',
    { resolution: 'completed', comment: 'Done' },
    {
      type: 'todo_resolve',
      sessionId: session.id,
      seq: 4,
      resolution: 'completed',
      comment: 'Done',
    },
  ],
  [
    'todo rejection',
    'todos/4/resolve',
    { resolution: 'rejected', comment: null },
    {
      type: 'todo_resolve',
      sessionId: session.id,
      seq: 4,
      resolution: 'rejected',
      comment: null,
    },
  ],
  [
    'permission approval',
    'permission/approve',
    { requestId: 'permission-request' },
    {
      type: 'permission',
      sessionId: session.id,
      action: 'approve',
      requestId: 'permission-request',
    },
  ],
  [
    'permission rejection',
    'permission/reject',
    { requestId: 'permission-request' },
    {
      type: 'permission',
      sessionId: session.id,
      action: 'reject',
      requestId: 'permission-request',
    },
  ],
  [
    'denied action retry',
    'permission-denials/5/retry',
    {},
    { type: 'permission_retry', sessionId: session.id, seq: 5 },
  ],
  [
    'denied action dismissal',
    'permission-denials/5/dismiss',
    {},
    { type: 'permission_dismiss', sessionId: session.id, seq: 5 },
  ],
  [
    'primary task change',
    'primary-task',
    { taskId: 'task-new' },
    { type: 'primary_task', sessionId: session.id, taskId: 'task-new' },
  ],
  [
    'save review document',
    'review-document/save',
    {
      id: 'fixture-review',
      revision: 'fixture-revision',
      frontmatter: { title: 'Fixture title' },
      body: 'Fixture body',
    },
    {
      type: 'review_document_save',
      sessionId: session.id,
      id: 'fixture-review',
      revision: 'fixture-revision',
      frontmatter: { title: 'Fixture title' },
      body: 'Fixture body',
    },
  ],
  [
    'finish review document',
    'review-document/finish',
    {
      id: 'fixture-review',
      revision: 'fixture-revision',
      frontmatter: { title: 'Fixture title' },
      body: 'Fixture body',
    },
    {
      type: 'review_document_finish',
      sessionId: session.id,
      id: 'fixture-review',
      revision: 'fixture-revision',
      frontmatter: { title: 'Fixture title' },
      body: 'Fixture body',
    },
  ],
  [
    'finish review document discarding the unresponsive editor',
    'review-document/finish',
    {
      id: 'fixture-review',
      revision: 'fixture-revision',
      frontmatter: { title: 'Fixture title' },
      body: 'Fixture body',
      discardUnresponsiveEditor: true,
    },
    {
      type: 'review_document_finish',
      sessionId: session.id,
      id: 'fixture-review',
      revision: 'fixture-revision',
      frontmatter: { title: 'Fixture title' },
      body: 'Fixture body',
      discardUnresponsiveEditor: true,
    },
  ],
  [
    'post a comment discarding the unresponsive editor',
    'review-document/action',
    {
      id: 'fixture-review',
      revision: 'fixture-revision',
      frontmatter: { submit: false },
      body: 'Fixture comment',
      action: 'post_comment',
      discardUnresponsiveEditor: true,
    },
    {
      type: 'review_document_action',
      sessionId: session.id,
      id: 'fixture-review',
      revision: 'fixture-revision',
      frontmatter: { submit: false },
      body: 'Fixture comment',
      action: 'post_comment',
      discardUnresponsiveEditor: true,
    },
  ],
  [
    'post an approved review comment',
    'review-document/action',
    {
      id: 'fixture-review',
      revision: 'fixture-revision',
      frontmatter: { submit: false },
      body: 'Fixture comment',
      action: 'post_comment',
    },
    {
      type: 'review_document_action',
      sessionId: session.id,
      id: 'fixture-review',
      revision: 'fixture-revision',
      frontmatter: { submit: false },
      body: 'Fixture comment',
      action: 'post_comment',
    },
  ],
  [
    'submit a review document for its displayed PR',
    'review-document/action',
    {
      id: 'fixture-review',
      revision: 'fixture-revision',
      frontmatter: { steps: { submit: false } },
      body: 'Fixture PR body',
      action: 'create_pr',
      expectedPullRequestTarget: { kind: 'existing', number: 318 },
    },
    {
      type: 'review_document_action',
      sessionId: session.id,
      id: 'fixture-review',
      revision: 'fixture-revision',
      frontmatter: { steps: { submit: false } },
      body: 'Fixture PR body',
      action: 'create_pr',
      expectedPullRequestTarget: { kind: 'existing', number: 318 },
    },
  ],
  [
    'rewind conversation',
    'rewind',
    { messageId: 'fixture-user-message', mode: 'conversation' },
    {
      type: 'rewind',
      sessionId: session.id,
      messageId: 'fixture-user-message',
      mode: 'conversation',
    },
  ],
]

it.each(operationFactories)(
  '%s uses its operation definition',
  (_name, action, payload, expected) => {
    const actual = createSessionOperation(session.id, action, payload).match(
      (operation) => operation,
      (error) => ({ error: error.message }),
    )
    expect(actual).toEqual(expected)
  },
)

it.each([
  { name: 'empty', targets: [] },
  { name: 'blank', targets: ['   '] },
  { name: 'non-string', targets: [42] },
])('rejects Later until done with $name targets', ({ targets }) => {
  const actual = createSessionOperation(session.id, 'later', {
    preset: 'until_done',
    targets,
  }).match(
    (operation) => ({ operation }),
    (error) => ({ error: error.message }),
  )

  expect(actual).toEqual({ error: 'Invalid Later until done operation' })
})

it('keeps confirmation waiters distinct for different target values', () => {
  const taskA: SessionOperation = {
    type: 'primary_task',
    sessionId: session.id,
    taskId: 'task-a',
  }
  const taskB: SessionOperation = { ...taskA, taskId: 'task-b' }
  const titleA: SessionOperation = {
    type: 'title',
    sessionId: session.id,
    title: 'Title A',
  }
  const titleB: SessionOperation = { ...titleA, title: 'Title B' }
  const completedTodo: SessionOperation = {
    type: 'todo_resolve',
    sessionId: session.id,
    seq: 4,
    resolution: 'completed',
    comment: null,
  }
  const rejectedTodo: SessionOperation = {
    ...completedTodo,
    resolution: 'rejected',
  }
  const previewA: SessionOperation = {
    type: 'command_preview',
    sessionId: session.id,
    messageText: 'Run `! printf a`.',
    commands: ['printf a'],
  }
  const previewB: SessionOperation = {
    ...previewA,
    commands: ['printf b'],
  }
  const waitTargetsA: SessionOperation = {
    type: 'later_until_done',
    sessionId: session.id,
    targets: [
      'task-a',
      'https://github.com/example-org/sample-repository/pull/23',
    ],
  }
  const waitTargetsSameInDifferentOrder: SessionOperation = {
    ...waitTargetsA,
    targets: [
      'https://github.com/example-org/sample-repository/pull/23',
      'task-a',
    ],
  }
  const waitTargetsB: SessionOperation = {
    ...waitTargetsA,
    targets: [
      'task-b',
      'https://github.com/example-org/sample-repository/pull/23',
    ],
  }
  const keys = () => [
    sessionOperationKey(taskA),
    sessionOperationKey(taskB),
    sessionOperationKey(titleA),
    sessionOperationKey(titleB),
    sessionOperationKey(completedTodo),
    sessionOperationKey(rejectedTodo),
    sessionOperationKey(previewA),
    sessionOperationKey(previewB),
    sessionOperationKey(waitTargetsA),
    sessionOperationKey(waitTargetsSameInDifferentOrder),
    sessionOperationKey(waitTargetsB),
  ]

  expect(keys()).toEqual([
    'test-session:primary_task:task-a',
    'test-session:primary_task:task-b',
    'test-session:title:Title A',
    'test-session:title:Title B',
    'test-session:todo_resolve:4:completed:',
    'test-session:todo_resolve:4:rejected:',
    'test-session:command_preview:["Run `! printf a`.",["printf a"]]',
    'test-session:command_preview:["Run `! printf a`.",["printf b"]]',
    `${session.id}:later_until_done:["https://github.com/example-org/sample-repository/pull/23","task-a"]`,
    `${session.id}:later_until_done:["https://github.com/example-org/sample-repository/pull/23","task-a"]`,
    `${session.id}:later_until_done:["https://github.com/example-org/sample-repository/pull/23","task-b"]`,
  ])
})

it.each([
  ['repository', 'example-org', 'example-infrastructure'],
  ['owner', 'example-team', 'example-repository'],
] as const)(
  'keeps merge operation keys distinct by %s',
  (_dimension, owner, repo) => {
    const firstOperation: SessionOperation = {
      type: 'merge',
      sessionId: session.id,
      number: 42,
      owner: 'example-org',
      repo: 'example-repository',
      expectedHeadSha: 'fixture-first-head',
    }
    const secondOperation: SessionOperation = {
      ...firstOperation,
      owner,
      repo,
    }

    const keys = () => [
      sessionOperationKey(firstOperation),
      sessionOperationKey(secondOperation),
    ]
    expect(keys()).toEqual([
      `${session.id}:merge:42:example-org/example-repository`,
      `${session.id}:merge:42:${owner}/${repo}`,
    ])
  },
)

it.each(requests)(
  '$name uses its session operation definition',
  async (testCase) => {
    const response =
      testCase.response === undefined
        ? new Response(null, { status: 204 })
        : Response.json(testCase.response)
    const fetchMock = vi.fn<typeof fetch>().mockResolvedValue(response)
    vi.stubGlobal('fetch', fetchMock)

    const result = await submitSessionOperation(testCase.operation)
    const requestUrl = `/api/sessions/test-session/${testCase.path}`
    const requestInit =
      testCase.body === undefined
        ? { method: 'POST' }
        : {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify(testCase.body),
          }

    const actual = result.match(
      (value) => ({ type: 'success' as const, value }),
      (error) => ({ type: 'error' as const, message: error.message }),
    )
    const getSnapshot = () => ({ calls: fetchMock.mock.calls, result: actual })
    expect(getSnapshot()).toEqual({
      calls: [[requestUrl, requestInit]],
      result: { type: 'success', value: testCase.response },
    })
  },
)

it.each(requests.filter(({ response }) => response !== undefined))(
  '$name returns the response JSON',
  async (testCase) => {
    const response = Response.json(testCase.response)
    vi.stubGlobal('fetch', vi.fn<typeof fetch>().mockResolvedValue(response))
    const result = await submitSessionOperation(testCase.operation)
    const actual = result.match(
      (value) => value,
      (error) => error.message,
    )

    expect(actual).toEqual(testCase.response)
  },
)

it('returns current close checks when a confirmed discard no longer matches', async () => {
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>().mockResolvedValue(
      Response.json(
        {
          error: 'The worktree changed after confirmation.',
          code: 'close_checks_changed',
          checks: {
            path: '/workspace/sample-worktree',
            files: ['src/sample.ts', 'tmp/new-output.log'],
            changes: [
              { status: 'M', path: 'src/sample.ts' },
              { status: '??', path: 'tmp/new-output.log' },
            ],
            commits: [
              { sha: 'sample-sha', subject: 'add sample behavior' },
              { sha: 'new-sample-sha', subject: 'add another sample behavior' },
            ],
            commitInspectionUnavailable: false,
            branch: 'feature/sample-change',
            merged: true,
            reason: null,
            processes: [],
            processInspectionUnavailable: false,
            worktrees: [],
          },
        },
        { status: 409 },
      ),
    ),
  )

  const result = await submitSessionOperation({
    type: 'close',
    sessionId: session.id,
    keepWorktree: false,
    stopAndClose: true,
    discard: {
      'test-session': {
        path: '/workspace/sample-worktree',
        branch: 'feature/sample-change',
        changes: [{ status: 'M', path: 'src/sample.ts' }],
        commits: ['sample-sha'],
      },
    },
  })
  const actual = result.match(
    () => ({ type: 'success' as const }),
    (error) => {
      const operationError = error as SessionOperationError
      return {
        type: 'error' as const,
        message: operationError.message,
        code: operationError.code,
        checks: operationError.checks,
      }
    },
  )

  expect(actual).toEqual({
    type: 'error',
    message: 'The worktree changed after confirmation.',
    code: 'close_checks_changed',
    checks: {
      path: '/workspace/sample-worktree',
      files: ['src/sample.ts', 'tmp/new-output.log'],
      changes: [
        { status: 'M', path: 'src/sample.ts' },
        { status: '??', path: 'tmp/new-output.log' },
      ],
      commits: [
        { sha: 'sample-sha', subject: 'add sample behavior' },
        { sha: 'new-sample-sha', subject: 'add another sample behavior' },
      ],
      commitInspectionUnavailable: false,
      branch: 'feature/sample-change',
      merged: true,
      reason: null,
      processes: [],
      processInspectionUnavailable: false,
      worktrees: [],
    },
  })
})

it('returns a direct review action failure with its updated revision', async () => {
  const fetchMock = vi.fn<typeof fetch>().mockResolvedValue(
    Response.json({
      success: false,
      error: 'The example comment could not be posted.',
      revision: 'fixture-updated-revision',
    }),
  )
  vi.stubGlobal('fetch', fetchMock)

  const result = await submitSessionOperation({
    type: 'review_document_action',
    sessionId: session.id,
    id: 'fixture-review-document',
    revision: 'fixture-original-revision',
    frontmatter: { submit: true },
    body: 'Example comment',
    action: 'post_comment',
  })
  const actual = result.match(
    (value) => ({ type: 'success' as const, value }),
    (error) => ({
      type: 'error' as const,
      message: error.message,
      revision:
        'revision' in error && typeof error.revision === 'string'
          ? error.revision
          : null,
    }),
  )

  expect(actual).toEqual({
    type: 'error',
    message: 'The example comment could not be posted.',
    revision: 'fixture-updated-revision',
  })
})

it.each([
  {
    code: 'review_document_changed',
    responseError:
      'This draft changed after it was opened. Refresh the draft and try the action again.',
    expected:
      'This draft changed after it was opened. Refresh the draft and try the action again.',
  },
  {
    code: 'review_action_conflict',
    responseError:
      'This review action conflicts with the current action state. Wait for it to finish, then retry.',
    expected:
      'This review action conflicts with the current action state. Wait for it to finish, then retry.',
  },
  {
    code: 'review_editor_unsaved',
    responseError: 'The editor in tmux has unsaved input.',
    expected: 'The editor in tmux has unsaved input.',
  },
  {
    code: 'review_editor_unresponsive',
    responseError: 'The editor in tmux is not responding.',
    expected: 'The editor in tmux is not responding.',
  },
])('explains a review document action conflict ($code)', async (testCase) => {
  vi.stubGlobal(
    'fetch',
    vi
      .fn<typeof fetch>()
      .mockResolvedValue(
        Response.json(
          { code: testCase.code, error: testCase.responseError },
          { status: 409 },
        ),
      ),
  )

  const result = await submitSessionOperation({
    type: 'review_document_action',
    sessionId: session.id,
    id: 'fixture-review-document',
    revision: 'fixture-original-revision',
    frontmatter: { submit: true },
    body: 'Example pull request',
    action: 'create_pr',
  })
  const actual = result.match(
    () => ({ type: 'success' as const }),
    (error) => ({ type: 'error' as const, message: error.message }),
  )

  expect(actual).toEqual({ type: 'error', message: testCase.expected })
})

it.each([
  {
    name: 'save',
    type: 'review_document_save' as const,
    code: 'review_document_changed',
    message: 'The saved draft has a newer revision.',
  },
  {
    name: 'finish',
    type: 'review_document_finish' as const,
    code: 'review_document_changed',
    message: 'The saved draft has a newer revision.',
  },
  {
    name: 'finish with unsaved editor input',
    type: 'review_document_finish' as const,
    code: 'review_editor_unsaved',
    message: 'The editor in tmux has unsaved input.',
  },
  {
    name: 'finish with an unresponsive editor',
    type: 'review_document_finish' as const,
    code: 'review_editor_unresponsive',
    message: 'The editor in tmux is not responding.',
  },
])(
  'preserves the conflict code when $name fails',
  async ({ type, code, message }) => {
    vi.stubGlobal(
      'fetch',
      vi
        .fn<typeof fetch>()
        .mockResolvedValue(
          Response.json({ code, error: message }, { status: 409 }),
        ),
    )

    const result = await submitSessionOperation({
      type,
      sessionId: session.id,
      id: 'fixture-review-document',
      revision: 'fixture-original-revision',
      frontmatter: { submit: true },
      body: 'Example draft',
    })
    const actual = result.match(
      () => ({ type: 'success' as const }),
      (error) => ({
        type: 'error' as const,
        code: 'code' in error ? (error.code ?? null) : null,
        message: error.message,
      }),
    )

    expect(actual).toEqual({ type: 'error', code, message })
  },
)

it('marks a stale PR target failure as non-retryable', async () => {
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>().mockResolvedValue(
      Response.json({
        success: false,
        error:
          'The pull request target changed after approval. Send the draft back for review before submitting again.',
        revision: 'fixture-revision',
        retryable: false,
      }),
    ),
  )

  const result = await submitSessionOperation({
    type: 'review_document_action',
    sessionId: session.id,
    id: 'fixture-review-document',
    revision: 'fixture-revision',
    frontmatter: { submit: true },
    body: 'Example pull request',
    action: 'create_pr',
    expectedPullRequestTarget: { kind: 'existing', number: 318 },
  })
  const actual = result.match(
    (value) => ({ type: 'success' as const, value }),
    (error) => ({
      type: 'error' as const,
      message: error.message,
      retryable:
        'retryable' in error && typeof error.retryable === 'boolean'
          ? error.retryable
          : null,
    }),
  )

  expect(actual).toEqual({
    type: 'error',
    message:
      'The pull request target changed after approval. Send the draft back for review before submitting again.',
    retryable: false,
  })
})

const sessionReducerCases: [
  string,
  SessionOperation,
  readonly Session[],
  Session[],
][] = [
  [
    'sets Starred',
    { type: 'today', sessionId: session.id, isToday: true },
    [session],
    [{ ...session, isToday: true }],
  ],
  [
    'moves to Later',
    {
      type: 'later',
      sessionId: session.id,
      preset: 'tomorrow',
      expectedDeadline: '2030-01-02T09:00:00Z',
    },
    [session],
    [
      {
        ...session,
        category: 'later',
        categoryWhenNotLater: 'needs_action',
        laterUntil: '2030-01-02T09:00:00Z',
      },
    ],
  ],
  [
    'drops the wait until done when moved to Later',
    {
      type: 'later',
      sessionId: session.id,
      preset: 'tomorrow',
      expectedDeadline: '2030-01-02T09:00:00Z',
    },
    [{ ...session, untilDone: { waiting: true, targets: [] } }],
    [
      {
        ...session,
        category: 'later',
        categoryWhenNotLater: 'needs_action',
        laterUntil: '2030-01-02T09:00:00Z',
      },
    ],
  ],
  [
    'waits in Later until selected blockers are resolved',
    {
      type: 'later_until_done',
      sessionId: session.id,
      targets: ['task-dependency'],
    },
    [session],
    [
      {
        ...session,
        category: 'later',
        categoryWhenNotLater: 'needs_action',
        laterUntil: null,
        untilDone: { waiting: true, targets: [] },
      },
    ],
  ],
  [
    'returns from Later',
    { type: 'back_now', sessionId: session.id },
    [
      {
        ...session,
        category: 'later',
        categoryWhenNotLater: 'in_progress',
        laterUntil: '2030-01-02T09:00:00Z',
      },
    ],
    [{ ...session, category: 'in_progress', laterUntil: null }],
  ],
  [
    'keeps an already returned session unchanged',
    { type: 'back_now', sessionId: session.id },
    [{ ...session, category: 'in_progress', laterUntil: null }],
    [{ ...session, category: 'in_progress', laterUntil: null }],
  ],
  [
    'closes the session',
    { type: 'close', sessionId: session.id, keepWorktree: false },
    [session],
    [],
  ],
  [
    'changes primary task',
    { type: 'primary_task', sessionId: session.id, taskId: 'task-new' },
    [session],
    [{ ...session, task: session.tasks?.[1] ?? null }],
  ],
  [
    'changes session title',
    { type: 'title', sessionId: session.id, title: 'A clearer title' },
    [session],
    [{ ...session, title: 'A clearer title' }],
  ],
  [
    'leaves the title unchanged while clearing its manual override',
    { type: 'title', sessionId: session.id, title: '  ' },
    [session],
    [session],
  ],
]

it.each(sessionReducerCases)(
  '%s immediately changes the session view',
  (_name, operation, base, expected) => {
    expect(applySessionOperation(base, operation)).toEqual(expected)
  },
)

it('keeps unaffected session objects during an optimistic session operation', () => {
  const untouchedSession = { ...session, id: 'untouched-session' }
  const sessions = [session, untouchedSession]
  const projectedSessions = applySessionOperation(sessions, {
    type: 'title',
    sessionId: session.id,
    title: 'Updated task',
  })

  const identity = () => [
    projectedSessions[0] === sessions[0],
    projectedSessions[1] === sessions[1],
  ]
  expect(identity()).toEqual([false, true])
})

const conversationReducerCases: [
  string,
  SessionOperation,
  ConversationResponse,
][] = [
  [
    'sends a message',
    {
      type: 'message',
      sessionId: session.id,
      content: 'Inspect this image.',
      attachments: [
        {
          name: 'sample-image.png',
          mimeType: 'image/png',
          data: 'AQID',
          size: 3,
        },
      ],
      messageCountBefore: 4,
    },
    {
      ...conversation,
      messages: [
        ...conversation.messages,
        {
          type: 'queued_user',
          content: [
            { type: 'text', text: 'Inspect this image.' },
            {
              type: 'image',
              source: 'data:image/png;base64,AQID',
              available: true,
            },
          ],
          sending: true,
        },
      ],
      total: 5,
    },
  ],
  [
    'answers a question',
    {
      type: 'answer',
      sessionId: session.id,
      requestId: 'question-request',
      answers: { 'Choose an option': 'Option A' },
    },
    {
      ...conversation,
      messages: [
        {
          ...questionMessage,
          questions: questionMessage.questions.map((question) => ({
            ...question,
            answer: 'Option A',
          })),
        },
        proposalMessage,
        todoMessage,
        deniedMessage,
      ],
    },
  ],
  [
    'skips a question',
    {
      type: 'answer',
      sessionId: session.id,
      requestId: 'question-request',
      skip: true,
    },
    {
      ...conversation,
      messages: [proposalMessage, todoMessage, deniedMessage],
      activeQuestionIndex: null,
    },
  ],
  [
    'keeps an own proposal hidden while its answer is pending',
    {
      type: 'proposal_answer',
      sessionId: session.id,
      seq: 3,
      choice: 0,
      comment: null,
    },
    conversation,
  ],
  [
    'keeps an own to-do hidden while its completion is pending',
    {
      type: 'todo_resolve',
      sessionId: session.id,
      seq: 4,
      resolution: 'completed',
      comment: 'Done',
    },
    conversation,
  ],
  [
    'keeps an own to-do hidden while its rejection is pending',
    {
      type: 'todo_resolve',
      sessionId: session.id,
      seq: 4,
      resolution: 'rejected',
      comment: 'Not needed',
    },
    conversation,
  ],
  [
    'resolves a denied action retry',
    { type: 'permission_retry', sessionId: session.id, seq: 5 },
    {
      ...conversation,
      messages: [
        questionMessage,
        proposalMessage,
        todoMessage,
        { ...deniedMessage, resolved: true, resolution: 'approved' },
      ],
    },
  ],
  [
    'dismisses a denied action',
    { type: 'permission_dismiss', sessionId: session.id, seq: 5 },
    {
      ...conversation,
      messages: [
        questionMessage,
        proposalMessage,
        todoMessage,
        { ...deniedMessage, resolved: true, resolution: 'dismissed' },
      ],
    },
  ],
]

it.each(conversationReducerCases)(
  '%s applies its optimistic conversation state',
  (_name, operation, expected) => {
    expect(applyConversationOperation(conversation, operation)).toEqual(
      expected,
    )
  },
)

it('keeps an own pending proposal hidden without changing a same-sequence child card', () => {
  const childCard: PendingCard = {
    sessionId: 'child-session',
    sessionTitle: 'Child task',
    item: { ...proposalMessage, createdAt: '2026-01-01T00:00:00Z' },
  }
  const ownCard: PendingCard = {
    sessionId: session.id,
    sessionTitle: session.title,
    own: true,
    item: { ...proposalMessage, createdAt: '2026-01-01T00:01:00Z' },
  }
  const conversationWithCards = {
    ...conversation,
    pendingDescendantCards: [ownCard, childCard],
  }
  const operation: SessionOperation = {
    type: 'proposal_answer',
    sessionId: session.id,
    seq: proposalMessage.seq,
    choice: 0,
    comment: 'Use the first option.',
  }

  expect(applyConversationOperation(conversationWithCards, operation)).toEqual({
    ...conversationWithCards,
    pendingDescendantCards: [ownCard, childCard],
  })
})

it('keeps an own pending to-do hidden until its resolution is confirmed', () => {
  const ownCard: PendingCard = {
    sessionId: session.id,
    sessionTitle: session.title,
    own: true,
    item: { ...todoMessage, createdAt: '2026-01-01T00:01:00Z' },
  }
  const conversationWithCards = {
    ...conversation,
    pendingDescendantCards: [ownCard],
  }
  const operation: SessionOperation = {
    type: 'todo_resolve',
    sessionId: session.id,
    seq: todoMessage.seq,
    resolution: 'completed',
    comment: 'Finished the fixture task.',
  }

  expect(applyConversationOperation(conversationWithCards, operation)).toEqual(
    conversationWithCards,
  )
})

it('keeps a child proposal in the list while it is being answered', () => {
  const ownCard: PendingCard = {
    sessionId: session.id,
    sessionTitle: session.title,
    own: true,
    item: { ...proposalMessage, createdAt: '2026-01-01T00:00:00Z' },
  }
  const childCard: PendingCard = {
    sessionId: 'child-session',
    sessionTitle: 'Child task',
    item: { ...proposalMessage, createdAt: '2026-01-01T00:01:00Z' },
  }
  const conversationWithCards = {
    ...conversation,
    pendingDescendantCards: [ownCard, childCard],
  }
  const operation: SessionOperation = {
    type: 'proposal_answer',
    sessionId: childCard.sessionId,
    seq: proposalMessage.seq,
    choice: 1,
    comment: null,
  }

  expect(applyConversationOperation(conversationWithCards, operation)).toEqual(
    conversationWithCards,
  )
})

it('keeps a child to-do in the list while it is being resolved', () => {
  const ownCard: PendingCard = {
    sessionId: session.id,
    sessionTitle: session.title,
    own: true,
    item: { ...todoMessage, createdAt: '2026-01-01T00:00:00Z' },
  }
  const childCard: PendingCard = {
    sessionId: 'child-session',
    sessionTitle: 'Child task',
    item: { ...todoMessage, createdAt: '2026-01-01T00:01:00Z' },
  }
  const conversationWithCards = {
    ...conversation,
    pendingDescendantCards: [ownCard, childCard],
  }
  const operation: SessionOperation = {
    type: 'todo_resolve',
    sessionId: childCard.sessionId,
    seq: todoMessage.seq,
    resolution: 'completed',
    comment: null,
  }

  expect(applyConversationOperation(conversationWithCards, operation)).toEqual(
    conversationWithCards,
  )
})

const childCardConfirmationCases: {
  name: string
  operation: SessionOperation
  cards: PendingCard[]
  expected: boolean
}[] = [
  {
    name: 'confirms a child proposal after its pending card disappears',
    operation: {
      type: 'proposal_answer',
      sessionId: 'child-session',
      seq: proposalMessage.seq,
      choice: 1,
      comment: null,
    },
    cards: [
      {
        sessionId: session.id,
        sessionTitle: session.title,
        own: true,
        item: { ...proposalMessage, createdAt: '2026-01-01T00:00:00Z' },
      },
    ],
    expected: true,
  },
  {
    name: 'does not confirm a child proposal while its pending card remains',
    operation: {
      type: 'proposal_answer',
      sessionId: 'child-session',
      seq: proposalMessage.seq,
      choice: 1,
      comment: null,
    },
    cards: [
      {
        sessionId: 'child-session',
        sessionTitle: 'Child task',
        item: { ...proposalMessage, createdAt: '2026-01-01T00:00:00Z' },
      },
    ],
    expected: false,
  },
  {
    name: 'confirms a child to-do after its pending card disappears',
    operation: {
      type: 'todo_resolve',
      sessionId: 'child-session',
      seq: todoMessage.seq,
      resolution: 'completed',
      comment: null,
    },
    cards: [
      {
        sessionId: session.id,
        sessionTitle: session.title,
        own: true,
        item: { ...todoMessage, createdAt: '2026-01-01T00:00:00Z' },
      },
    ],
    expected: true,
  },
  {
    name: 'does not confirm a child to-do while its pending card remains',
    operation: {
      type: 'todo_resolve',
      sessionId: 'child-session',
      seq: todoMessage.seq,
      resolution: 'completed',
      comment: null,
    },
    cards: [
      {
        sessionId: 'child-session',
        sessionTitle: 'Child task',
        item: { ...todoMessage, createdAt: '2026-01-01T00:00:00Z' },
      },
    ],
    expected: false,
  },
]

it.each(childCardConfirmationCases)(
  '$name',
  ({ operation, cards, expected }) => {
    expect(
      isConversationOperationConfirmed(
        { ...conversation, pendingDescendantCards: cards },
        operation,
        null,
        session.id,
      ),
    ).toBe(expected)
  },
)

it('replaces an optimistic message when the server returns it', () => {
  const operation: SessionOperation = {
    type: 'message',
    sessionId: session.id,
    content: 'A message',
    messageCountBefore: conversation.total,
  }
  const serverConversation: ConversationResponse = {
    ...conversation,
    messages: [...conversation.messages, { type: 'user', text: 'A message' }],
    total: conversation.total + 1,
  }

  expect(applyConversationOperation(serverConversation, operation)).toEqual(
    serverConversation,
  )
})

it('confirms a message after it appears in the server response', () => {
  const operation: SessionOperation = {
    type: 'message',
    sessionId: session.id,
    content: 'A message',
    messageCountBefore: conversation.total,
  }
  const serverConversation: ConversationResponse = {
    ...conversation,
    messages: [...conversation.messages, { type: 'user', text: 'A message' }],
    total: conversation.total + 1,
  }

  expect(
    isConversationOperationConfirmed(serverConversation, operation, null),
  ).toBe(true)
})

it('reconciles a queued message ID before trailing todo and permission items', () => {
  const operation: SessionOperation = {
    type: 'message',
    sessionId: session.id,
    content: 'A message',
    queuedPromptId: 'fixture-message-id',
    messageCountBefore: conversationWithTrailingItems.total,
  }
  const serverConversation: ConversationResponse = {
    ...conversationWithTrailingItems,
    messages: [
      messageBeforeTrailingItems,
      { type: 'user', text: 'A message', queuedPromptId: 'fixture-message-id' },
      ...conversationWithTrailingItems.messages.slice(1),
    ],
    total: conversationWithTrailingItems.total + 1,
  }

  expect(applyConversationOperation(serverConversation, operation)).toEqual(
    serverConversation,
  )
  expect(
    isConversationOperationConfirmed(serverConversation, operation, null),
  ).toBe(true)
})

const operationWithReservedMessageId: SessionOperation = {
  type: 'message',
  sessionId: session.id,
  content: 'A message',
  queuedPromptId: 'fixture-message-id',
  messageCountBefore: 1,
}
const conversationWithInProgressTool: ConversationResponse = {
  ...conversation,
  messages: [{ type: 'tool_in_progress', tool: 'exec' }],
  total: 1,
  hasUnansweredProposal: false,
  activeQuestionIndex: null,
}
const conversationAfterMessageDelivery: ConversationResponse = {
  ...conversationWithInProgressTool,
  messages: [
    { type: 'user', text: 'A message', queuedPromptId: 'fixture-message-id' },
    { type: 'tool_in_progress', tool: 'exec' },
  ],
  total: 2,
}

it('shows the queued message before delivery while a tool is in progress', () => {
  expect(
    applyConversationOperation(
      conversationWithInProgressTool,
      operationWithReservedMessageId,
    ),
  ).toEqual({
    ...conversationWithInProgressTool,
    messages: [
      { type: 'tool_in_progress', tool: 'exec' },
      {
        type: 'queued_user',
        content: [{ type: 'text', text: 'A message' }],
        queuedPromptId: 'fixture-message-id',
        sending: true,
      },
    ],
    total: 2,
    hasUnansweredProposal: false,
    activeQuestionIndex: null,
  })
})

it('reconciles a delivered message inserted before an in-progress tool', () => {
  expect(
    applyConversationOperation(
      conversationAfterMessageDelivery,
      operationWithReservedMessageId,
    ),
  ).toEqual(conversationAfterMessageDelivery)
})

it('reconciles an unresolved queued user by its prompt ID', () => {
  const operation: SessionOperation = {
    type: 'message',
    sessionId: session.id,
    content: 'A message',
    queuedPromptId: 'fixture-message-id',
    messageCountBefore: conversationWithTrailingItems.total,
  }
  const serverConversation: ConversationResponse = {
    ...conversationWithTrailingItems,
    messages: [
      messageBeforeTrailingItems,
      {
        type: 'queued_user',
        content: [{ type: 'text', text: 'A message' }],
        queuedPromptId: 'fixture-message-id',
      },
      ...conversationWithTrailingItems.messages.slice(1),
    ],
    total: conversationWithTrailingItems.total + 1,
  }

  expect(applyConversationOperation(serverConversation, operation)).toEqual(
    serverConversation,
  )
  expect(
    isConversationOperationConfirmed(serverConversation, operation, null),
  ).toBe(true)
})

it('confirms a cancelled queued user from the server response', () => {
  const serverConversation: ConversationResponse = {
    ...conversationWithTrailingItems,
    confirmedQueuedPromptIds: ['fixture-message-id'],
  }

  expect(
    isConversationOperationConfirmed(
      serverConversation,
      operationWithReservedMessageId,
      null,
    ),
  ).toBe(true)
})

it('keeps a same-text message with a different queued ID unconfirmed', () => {
  const operation: SessionOperation = {
    type: 'message',
    sessionId: session.id,
    content: 'A message',
    queuedPromptId: 'fixture-message-id',
    messageCountBefore: conversationWithTrailingItems.total,
  }
  const serverConversation: ConversationResponse = {
    ...conversationWithTrailingItems,
    messages: [
      messageBeforeTrailingItems,
      { type: 'user', text: 'A message', queuedPromptId: 'other-message-id' },
      ...conversationWithTrailingItems.messages.slice(1),
    ],
    total: conversationWithTrailingItems.total + 1,
  }
  const optimisticConversation: ConversationResponse = {
    ...serverConversation,
    messages: [
      ...serverConversation.messages,
      {
        type: 'queued_user',
        content: [{ type: 'text', text: 'A message' }],
        queuedPromptId: 'fixture-message-id',
        sending: true,
      },
    ],
    total: serverConversation.total + 1,
  }

  expect(applyConversationOperation(serverConversation, operation)).toEqual(
    optimisticConversation,
  )
  expect(
    isConversationOperationConfirmed(serverConversation, operation, null),
  ).toBe(false)
})

const sessionListConfirmationCases: [
  string,
  SessionOperation,
  readonly Session[],
  boolean,
][] = [
  [
    'keeps Starred pending for an old session snapshot',
    { type: 'today', sessionId: session.id, isToday: true },
    [session],
    false,
  ],
  [
    'confirms Starred from a matching session snapshot',
    { type: 'today', sessionId: session.id, isToday: true },
    [{ ...session, isToday: true }],
    true,
  ],
  [
    'confirms Later from its scheduled deadline',
    {
      type: 'later',
      sessionId: session.id,
      preset: 'tomorrow',
      expectedDeadline: '2030-01-02T09:00:00Z',
    },
    [
      {
        ...session,
        category: 'later',
        categoryWhenNotLater: 'needs_action',
        laterUntil: '2030-01-02T09:00:00Z',
      },
    ],
    true,
  ],
  [
    'keeps Later pending when the session is still in its old category',
    {
      type: 'later',
      sessionId: session.id,
      preset: 'tomorrow',
      expectedDeadline: '2030-01-02T09:00:00Z',
    },
    [session],
    false,
  ],
  [
    'keeps Later pending while the session still waits until done',
    {
      type: 'later',
      sessionId: session.id,
      preset: 'until_it_changes',
      expectedDeadline: null,
    },
    [
      {
        ...session,
        category: 'later',
        laterUntil: null,
        untilDone: { waiting: true, targets: [] },
      },
    ],
    false,
  ],
  [
    'confirms Later until done from a session with no deadline',
    {
      type: 'later_until_done',
      sessionId: session.id,
      targets: ['task-dependency'],
    },
    [
      {
        ...session,
        category: 'later',
        categoryWhenNotLater: 'needs_action',
        laterUntil: null,
      },
    ],
    true,
  ],
  [
    'keeps Later until done pending while the session remains active',
    {
      type: 'later_until_done',
      sessionId: session.id,
      targets: ['task-dependency'],
    },
    [session],
    false,
  ],
  [
    'confirms Back now after the session leaves Later',
    { type: 'back_now', sessionId: session.id },
    [session],
    true,
  ],
  [
    'keeps Back now pending while the session remains in Later',
    { type: 'back_now', sessionId: session.id },
    [
      {
        ...session,
        category: 'later',
        categoryWhenNotLater: 'needs_action',
        laterUntil: '2030-01-02T09:00:00Z',
      },
    ],
    false,
  ],
  [
    'confirms Close when the session leaves the snapshot',
    { type: 'close', sessionId: session.id, keepWorktree: false },
    [],
    true,
  ],
  [
    'keeps Close pending while the session remains in the snapshot',
    { type: 'close', sessionId: session.id, keepWorktree: false },
    [session],
    false,
  ],
  [
    'confirms the selected primary task',
    { type: 'primary_task', sessionId: session.id, taskId: 'task-new' },
    [{ ...session, task: session.tasks?.[1] ?? null }],
    true,
  ],
  [
    'keeps a primary task change pending on the old task',
    { type: 'primary_task', sessionId: session.id, taskId: 'task-new' },
    [session],
    false,
  ],
  [
    'confirms a title change from a matching session snapshot',
    { type: 'title', sessionId: session.id, title: 'A clearer title' },
    [{ ...session, title: 'A clearer title' }],
    true,
  ],
  [
    'keeps a title change pending for the old session snapshot',
    { type: 'title', sessionId: session.id, title: 'A clearer title' },
    [session],
    false,
  ],
  [
    'does not predict the generated title after clearing its manual override',
    { type: 'title', sessionId: session.id, title: '' },
    [session],
    false,
  ],
]

it.each(sessionListConfirmationCases)(
  '%s',
  (_name, operation, serverSessions, expected) => {
    expect(isSessionOperationConfirmed(operation, serverSessions)).toEqual(
      expected,
    )
  },
)

it('does not wait for state confirmation when clearing a manual title', () => {
  expect(
    requiresStateConfirmation({
      type: 'title',
      sessionId: session.id,
      title: '  ',
    }),
  ).toEqual(false)
})

it('waits for session list confirmation when applying Later until done', () => {
  expect(
    requiresStateConfirmation({
      type: 'later_until_done',
      sessionId: session.id,
      targets: ['task-dependency'],
    }),
  ).toEqual(true)
})

it.each([
  {
    action: 'preview',
    operation: {
      type: 'command_preview',
      sessionId: session.id,
      messageText: 'Run `! printf safe`.',
      commands: ['printf safe'],
    },
  },
  {
    action: 'execute',
    operation: {
      type: 'command_execute',
      sessionId: session.id,
      messageText: 'Run `! printf safe`.',
      commands: ['printf safe'],
    },
  },
  {
    action: 'save',
    operation: {
      type: 'review_document_save',
      sessionId: session.id,
      id: 'fixture-review',
      revision: 'fixture-revision',
      frontmatter: { title: 'Fixture title' },
      body: 'Fixture body',
    },
  },
  {
    action: 'finish',
    operation: {
      type: 'review_document_finish',
      sessionId: session.id,
      id: 'fixture-review',
      revision: 'fixture-revision',
      frontmatter: { title: 'Fixture title' },
      body: 'Fixture body',
    },
  },
] satisfies { action: string; operation: SessionOperation }[])(
  'does not wait for state confirmation for $action',
  ({ operation }) => {
    expect(requiresStateConfirmation(operation)).toEqual(false)
  },
)

it('does not wait for server state after rewind', () => {
  expect(
    requiresStateConfirmation({
      type: 'rewind',
      sessionId: session.id,
      messageId: 'fixture-user-message',
      mode: 'conversation',
    }),
  ).toEqual(false)
})

const permissionMessage: Extract<ChatItem, { type: 'permission' }> = {
  type: 'permission',
  requestId: 'permission-request',
  tool: 'Shell',
  description: 'Run the formatter.',
}
const allowedActions: SessionActions = {
  message: true,
  answerQuestion: true,
  permission: { approve: true, reject: true },
  interrupt: true,
  openInTerminal: true,
  rewind: false,
}

const answeredQuestion: Extract<ChatItem, { type: 'question' }> = {
  ...questionMessage,
  questions: questionMessage.questions.map((question) => ({
    ...question,
    answer: 'Option A',
  })),
}
const answeredProposal = {
  ...proposalMessage,
  answer: { choice: 0, comment: 'Use the first option.' },
  resolved: true,
}
const ownProposalPendingCard: PendingCard = {
  sessionId: session.id,
  sessionTitle: session.title,
  own: true,
  item: { ...proposalMessage, createdAt: '2026-01-01T00:00:00Z' },
}
const ownTodoPendingCard: PendingCard = {
  sessionId: session.id,
  sessionTitle: session.title,
  own: true,
  item: { ...todoMessage, createdAt: '2026-01-01T00:00:00Z' },
}
const completedTodo = {
  ...todoMessage,
  completed: true,
  resolution: 'completed' as const,
  comment: 'Done.',
}
const rejectedTodo = {
  ...todoMessage,
  completed: true,
  resolution: 'rejected' as const,
  comment: 'Not needed',
}
const retriedPermission = { ...deniedMessage, resolved: true }

const conversationConfirmationCases: [
  string,
  SessionOperation,
  ConversationResponse,
  SessionActions | null,
  boolean,
][] = [
  [
    'keeps a question answer pending on the old answer',
    {
      type: 'answer',
      sessionId: session.id,
      requestId: 'question-request',
      answers: { 'Choose an option': 'Option A' },
    },
    conversation,
    allowedActions,
    false,
  ],
  [
    'confirms a question answer from the updated answer',
    {
      type: 'answer',
      sessionId: session.id,
      requestId: 'question-request',
      answers: { 'Choose an option': 'Option A' },
    },
    {
      ...conversation,
      messages: [answeredQuestion, ...conversation.messages.slice(1)],
    },
    allowedActions,
    true,
  ],
  [
    'confirms a skipped question after it disappears',
    {
      type: 'answer',
      sessionId: session.id,
      requestId: 'question-request',
      skip: true,
    },
    { ...conversation, messages: conversation.messages.slice(1) },
    allowedActions,
    true,
  ],
  [
    'keeps a proposal answer pending while the proposal is unresolved',
    {
      type: 'proposal_answer',
      sessionId: session.id,
      seq: proposalMessage.seq,
      choice: 0,
      comment: 'Use the first option.',
    },
    conversation,
    allowedActions,
    false,
  ],
  [
    'keeps an own proposal answer pending while its card remains',
    {
      type: 'proposal_answer',
      sessionId: session.id,
      seq: proposalMessage.seq,
      choice: 0,
      comment: 'Use the first option.',
    },
    {
      ...conversation,
      messages: conversation.messages.filter(
        (message) =>
          message.type !== 'proposal' || message.seq !== proposalMessage.seq,
      ),
      pendingDescendantCards: [ownProposalPendingCard],
    },
    allowedActions,
    false,
  ],
  [
    'confirms a proposal answer from the resolved proposal',
    {
      type: 'proposal_answer',
      sessionId: session.id,
      seq: proposalMessage.seq,
      choice: 0,
      comment: 'Use the first option.',
    },
    {
      ...conversation,
      messages: [
        questionMessage,
        answeredProposal,
        ...conversation.messages.slice(2),
      ],
      hasUnansweredProposal: false,
    },
    allowedActions,
    true,
  ],
  [
    'confirms an own proposal answer when its pending card disappears outside the loaded range',
    {
      type: 'proposal_answer',
      sessionId: session.id,
      seq: proposalMessage.seq,
      choice: 0,
      comment: 'Use the first option.',
    },
    {
      ...conversation,
      messages: conversation.messages.filter(
        (message) =>
          message.type !== 'proposal' || message.seq !== proposalMessage.seq,
      ),
    },
    allowedActions,
    true,
  ],
  [
    'keeps a todo completion pending while the todo is open',
    {
      type: 'todo_resolve',
      sessionId: session.id,
      seq: todoMessage.seq,
      resolution: 'completed',
      comment: 'Done.',
    },
    conversation,
    allowedActions,
    false,
  ],
  [
    'keeps an own to-do resolution pending while its card remains',
    {
      type: 'todo_resolve',
      sessionId: session.id,
      seq: todoMessage.seq,
      resolution: 'completed',
      comment: 'Done.',
    },
    {
      ...conversation,
      messages: conversation.messages.filter(
        (message) => message.type !== 'todo' || message.seq !== todoMessage.seq,
      ),
      pendingDescendantCards: [ownTodoPendingCard],
    },
    allowedActions,
    false,
  ],
  [
    'confirms a todo completion from the completed todo',
    {
      type: 'todo_resolve',
      sessionId: session.id,
      seq: todoMessage.seq,
      resolution: 'completed',
      comment: 'Done.',
    },
    {
      ...conversation,
      messages: [
        ...conversation.messages.slice(0, 2),
        completedTodo,
        deniedMessage,
      ],
    },
    allowedActions,
    true,
  ],
  [
    'confirms an own to-do resolution when its pending card disappears outside the loaded range',
    {
      type: 'todo_resolve',
      sessionId: session.id,
      seq: todoMessage.seq,
      resolution: 'completed',
      comment: 'Done.',
    },
    {
      ...conversation,
      messages: conversation.messages.filter(
        (message) => message.type !== 'todo' || message.seq !== todoMessage.seq,
      ),
    },
    allowedActions,
    true,
  ],
  [
    'keeps a todo rejection pending while the todo is open',
    {
      type: 'todo_resolve',
      sessionId: session.id,
      seq: todoMessage.seq,
      resolution: 'rejected',
      comment: 'Not needed',
    },
    conversation,
    allowedActions,
    false,
  ],
  [
    'confirms a todo rejection from the rejected todo',
    {
      type: 'todo_resolve',
      sessionId: session.id,
      seq: todoMessage.seq,
      resolution: 'rejected',
      comment: 'Not needed',
    },
    {
      ...conversation,
      messages: [
        ...conversation.messages.slice(0, 2),
        rejectedTodo,
        deniedMessage,
      ],
    },
    allowedActions,
    true,
  ],
  [
    'keeps permission approval pending while permission is available',
    {
      type: 'permission',
      sessionId: session.id,
      action: 'approve',
      requestId: 'permission-request',
    },
    {
      ...conversation,
      messages: [...conversation.messages, permissionMessage],
    },
    allowedActions,
    false,
  ],
  [
    'confirms permission approval after the action is disabled',
    {
      type: 'permission',
      sessionId: session.id,
      action: 'approve',
      requestId: 'permission-request',
    },
    {
      ...conversation,
      messages: [...conversation.messages, permissionMessage],
    },
    { ...allowedActions, permission: { approve: false, reject: true } },
    true,
  ],
  [
    'keeps a denied action retry pending while it is unresolved',
    { type: 'permission_retry', sessionId: session.id, seq: deniedMessage.seq },
    conversation,
    allowedActions,
    false,
  ],
  [
    'confirms a denied action retry from the resolved item',
    { type: 'permission_retry', sessionId: session.id, seq: deniedMessage.seq },
    {
      ...conversation,
      messages: [...conversation.messages.slice(0, 4), retriedPermission],
    },
    allowedActions,
    true,
  ],
  [
    'confirms a denied action dismissal from the resolved item',
    {
      type: 'permission_dismiss',
      sessionId: session.id,
      seq: deniedMessage.seq,
    },
    {
      ...conversation,
      messages: [
        ...conversation.messages.slice(0, 4),
        { ...deniedMessage, resolved: true, resolution: 'dismissed' },
      ],
    },
    allowedActions,
    true,
  ],
]

it.each(conversationConfirmationCases)(
  '%s',
  (_name, operation, serverConversation, actions, expected) => {
    expect(
      isConversationOperationConfirmed(serverConversation, operation, actions),
    ).toEqual(expected)
  },
)

it('does not confirm a second matching send from the first server message', () => {
  const firstOperation: SessionOperation = {
    type: 'message',
    sessionId: session.id,
    operationId: 'first-message',
    content: 'Repeated message',
    messageCountBefore: conversation.total,
  }
  const secondOperation: SessionOperation = {
    ...firstOperation,
    operationId: 'second-message',
    messageCountBefore: conversation.total + 1,
  }
  const serverConversation: ConversationResponse = {
    ...conversation,
    messages: [
      ...conversation.messages,
      { type: 'user', text: 'Repeated message' },
    ],
    total: conversation.total + 1,
  }

  const confirmationSnapshot = () => [
    isConversationOperationConfirmed(serverConversation, firstOperation, null),
    isConversationOperationConfirmed(serverConversation, secondOperation, null),
    sessionOperationKey(firstOperation),
    sessionOperationKey(secondOperation),
  ]
  expect(confirmationSnapshot()).toEqual([
    true,
    false,
    `${session.id}:message:first-message`,
    `${session.id}:message:second-message`,
  ])
})

it('keeps messages waiting for idle after the ones sent at once', () => {
  const conversation: ConversationResponse = {
    messages: [],
    backgroundTasks: [],
    start: 0,
    total: 0,
    hasUnansweredProposal: false,
    activeQuestionIndex: null,
  }
  const send = (content: string, whenIdle: boolean): SessionOperation => ({
    type: 'message',
    sessionId: session.id,
    content,
    queuedPromptId: content,
    ...(whenIdle ? { whenIdle } : {}),
  })

  expect(
    [send('later', true), send('now', false)].reduce(
      applyConversationOperation,
      conversation,
    ).messages,
  ).toEqual([
    {
      type: 'queued_user',
      content: [{ type: 'text', text: 'now' }],
      queuedPromptId: 'now',
      sending: true,
    },
    {
      type: 'queued_user',
      content: [{ type: 'text', text: 'later' }],
      queuedPromptId: 'later',
      whenIdle: true,
      sending: true,
    },
  ])
})
