import { expect, it } from 'vitest'

import {
  isConversationResponse,
  isReviewDocumentResponse,
  isSessionActions,
  isSessionTreeResponse,
} from '#components/conversation-pane-response'

const response = (message: unknown) => ({
  messages: [message],
  backgroundTasks: [],
  start: 0,
  total: 1,
  hasUnansweredProposal: false,
  activeQuestionIndex: null,
})

const validFile = {
  name: 'sample-layout.png',
  source: '/api/sessions/sample-session/files/sample-file',
  size: 1024,
  isImage: true,
  previewType: 'image',
  available: true,
}

const fileAttachment = (overrides: Record<string, unknown> = {}) => ({
  type: 'file_attachment',
  files: [validFile],
  caption: null,
  ...overrides,
})

const groupedToolSummary = (items: unknown[]) => ({
  type: 'tool_summary',
  summary: 'Read ×1',
  operations: [{ tool: 'Read', target: 'fixture/source.rs', failed: false }],
  items,
})

it.each([
  {
    name: 'accepts an assistant without an ID',
    message: { type: 'assistant', text: 'A fictional response.' },
    expected: true,
  },
  {
    name: 'rejects a non-string assistant ID',
    message: { type: 'assistant', id: 42, text: 'A fictional response.' },
    expected: false,
  },
  {
    name: 'accepts a user without an ID',
    message: { type: 'user', text: 'A fictional request.' },
    expected: true,
  },
  {
    name: 'rejects a non-string user ID',
    message: { type: 'user', id: 42, text: 'A fictional request.' },
    expected: false,
  },
  {
    name: 'accepts a user with content without an ID',
    message: {
      type: 'user_with_content',
      content: [{ type: 'text', text: 'A fictional request.' }],
    },
    expected: true,
  },
  {
    name: 'rejects a non-string ID on a user with content',
    message: {
      type: 'user_with_content',
      id: 42,
      content: [{ type: 'text', text: 'A fictional request.' }],
    },
    expected: false,
  },
])('validates optional message IDs: $name', ({ message, expected }) => {
  expect(isConversationResponse(response(message))).toEqual(expected)
})

const times = {
  since: '2030-05-02T14:02:00+00:00',
  until: '2030-05-02T14:32:00+00:00',
}

it.each([
  { name: 'both times', rest: times, expected: true },
  { name: 'no end', rest: { since: times.since }, expected: false },
  { name: 'a numeric start', rest: { ...times, since: 42 }, expected: false },
  { name: 'a string for a rest', rest: times.until, expected: false },
])('validates the rest of a running tool: $name', ({ rest, expected }) => {
  const message = { type: 'tool_in_progress', tool: 'sleep', rest }

  expect(isConversationResponse(response(message))).toEqual(expected)
})

it.each([
  {
    name: 'a resting one',
    rest: { state: 'resting', ...times },
    expected: true,
  },
  {
    name: 'a finished one',
    rest: { state: 'completed', since: times.since, endedAt: times.until },
    expected: true,
  },
  {
    name: 'a cut off one',
    rest: { state: 'cut_off', since: times.since },
    expected: true,
  },
  {
    name: 'a stopped one without its end',
    rest: { state: 'interrupted', since: times.since },
    expected: false,
  },
  {
    name: 'an unknown state',
    rest: { state: 'done', ...times },
    expected: false,
  },
])('validates a rest among the tool calls: $name', ({ rest, expected }) => {
  const message = {
    type: 'tool_summary',
    summary: '',
    items: [{ type: 'rest', ...rest }],
  }

  expect(isConversationResponse(response(message))).toEqual(expected)
})

const timedMessages = [
  { type: 'assistant', text: 'A fictional response.' },
  { type: 'narration', text: 'A fictional narration.' },
  { type: 'tool_summary', summary: 'Read ×1' },
]

it.each(timedMessages)('accepts a timestamp on a $type message', (message) => {
  const timed = { ...message, timestamp: '2030-09-12T03:00:00Z' }

  expect(isConversationResponse(response(timed))).toBe(true)
})

it.each(timedMessages)(
  'rejects a non-string timestamp on a $type message',
  (message) => {
    const timed = { ...message, timestamp: 1 }

    expect(isConversationResponse(response(timed))).toBe(false)
  },
)

it.each([
  {
    name: 'accepts stuck startup details',
    actions: {
      message: false,
      answerQuestion: false,
      interrupt: false,
      openInTerminal: true,
      rewind: false,
      startup: 'stuck',
      startupAt: '2026-01-01T05:32:00.000Z',
    },
    expected: true,
  },
  {
    name: 'accepts pending startup details',
    actions: {
      message: true,
      answerQuestion: false,
      interrupt: false,
      openInTerminal: true,
      rewind: false,
      startup: 'pending',
      startupAt: '2026-01-01T05:32:00.000Z',
    },
    expected: true,
  },
  {
    name: 'accepts the restart capability',
    actions: {
      message: true,
      answerQuestion: false,
      interrupt: false,
      openInTerminal: true,
      rewind: false,
      restart: true,
    },
    expected: true,
  },
  {
    name: 'rejects a non-boolean restart capability',
    actions: {
      message: true,
      answerQuestion: false,
      interrupt: false,
      openInTerminal: true,
      rewind: false,
      restart: 'available',
    },
    expected: false,
  },
  {
    name: 'accepts legacy actions without startup details',
    actions: {
      message: true,
      answerQuestion: false,
      interrupt: false,
      openInTerminal: false,
      rewind: false,
    },
    expected: true,
  },
  {
    name: 'rejects an unknown startup state',
    actions: {
      message: true,
      answerQuestion: false,
      interrupt: false,
      openInTerminal: false,
      rewind: false,
      startup: 'starting',
    },
    expected: false,
  },
])('$name', ({ actions, expected }) => {
  expect(isSessionActions(actions)).toEqual(expected)
})

it.each([
  {
    name: 'accepts related issue titles',
    response: {
      id: 'fixture-review',
      revision: 'fixture-revision',
      frontmatter: { parentIssue: 'sample-owner/sample-repo#42' },
      body: 'Sample issue body.',
      relatedIssueTitles: {
        'sample-owner/sample-repo#42': 'Sample parent title',
      },
    },
    expected: true,
  },
  {
    name: 'accepts an older response without related issue titles',
    response: {
      id: 'fixture-review',
      revision: 'fixture-revision',
      frontmatter: { parentIssue: 'sample-owner/sample-repo#42' },
      body: 'Sample issue body.',
    },
    expected: true,
  },
  {
    name: 'rejects a non-string related issue title',
    response: {
      id: 'fixture-review',
      revision: 'fixture-revision',
      frontmatter: { parentIssue: 'sample-owner/sample-repo#42' },
      body: 'Sample issue body.',
      relatedIssueTitles: { 'sample-owner/sample-repo#42': 42 },
    },
    expected: false,
  },
])('validates review-document $name', ({ response, expected }) => {
  expect(isReviewDocumentResponse(response)).toEqual(expected)
})

it('accepts a compact boundary event from the conversation API', () => {
  expect(
    isConversationResponse({
      messages: [
        {
          type: 'event',
          kind: 'compact_boundary',
          text: 'Context compacted',
          failed: false,
        },
      ],
      backgroundTasks: [],
      start: 0,
      total: 1,
      hasUnansweredProposal: false,
      activeQuestionIndex: null,
    }),
  ).toBe(true)
})

it.each([
  {
    name: 'accepts a pull request with changes requested',
    result: {
      outcome: 'resumed',
      taskId: 'sample-task-id',
      targets: [
        {
          id: 'sample-target-id',
          kind: 'github_pull_request',
          reference: 'sample-target-reference',
          title: 'Sample change',
          url: null,
          state: 'resolved',
          condition: 'changes_requested',
        },
      ],
      occurredAt: '2025-01-02T12:34:56Z',
    },
    expected: true,
  },
  {
    name: 'accepts a structured until-done result',
    result: {
      outcome: 'failed',
      taskId: 'sample-task-id',
      targets: [
        {
          id: 'sample-target-id',
          kind: 'tq_task',
          reference: 'sample-target-reference',
          title: 'Sample task',
          url: null,
          state: 'failed',
        },
      ],
      occurredAt: '2025-01-02T12:34:56Z',
      reason: 'Waiting target failure: Sample task was not completed',
    },
    expected: true,
  },
  {
    name: 'rejects an unknown until-done target state',
    result: {
      outcome: 'failed',
      taskId: 'sample-task-id',
      targets: [
        {
          id: 'sample-target-id',
          kind: 'tq_task',
          reference: 'sample-target-reference',
          title: 'Sample task',
          url: null,
          state: 'pending',
        },
      ],
      occurredAt: '2025-01-02T12:34:56Z',
      reason: 'Waiting target failure: Sample task was not completed',
    },
    expected: false,
  },
  {
    name: 'rejects an invalid until-done result timestamp',
    result: {
      outcome: 'failed',
      taskId: 'sample-task-id',
      targets: [
        {
          id: 'sample-target-id',
          kind: 'tq_task',
          reference: 'sample-target-reference',
          title: 'Sample task',
          url: null,
          state: 'failed',
        },
      ],
      occurredAt: 'invalid-timestamp',
      reason: 'Waiting target failure: Sample task was not completed',
    },
    expected: false,
  },
])('$name', ({ result, expected }) => {
  expect(
    isConversationResponse(
      response({
        type: 'event',
        kind: 'armyknife',
        text: 'Sample task was not completed · back in Needs action',
        failed: true,
        timestamp: '2025-01-02T12:34:56Z',
        untilDoneResult: result,
      }),
    ),
  ).toEqual(expected)
})

it.each([
  {
    name: 'complete Later target metadata',
    event: {
      type: 'event',
      kind: 'armyknife',
      text: 'Later until Fixture task',
      failed: false,
      targets: [
        {
          id: 'fixture-task-id',
          kind: 'tq_task',
          reference: 'fixture-task-id',
          title: 'Fixture task',
          url: null,
          state: 'waiting',
        },
      ],
      setAt: '2026-01-02T03:04:05+00:00',
    },
    expected: true,
  },
  {
    name: 'partial Later target metadata',
    event: {
      type: 'event',
      kind: 'armyknife',
      text: 'Later until Fixture task',
      failed: false,
      targets: [],
    },
    expected: false,
  },
  {
    name: 'malformed populated Later target metadata',
    event: {
      type: 'event',
      kind: 'armyknife',
      text: 'Later until Fixture task',
      failed: false,
      targets: [
        {
          id: 'fixture-task-id',
          kind: 'tq_task',
          reference: 'fixture-task-id',
          title: 'Fixture task',
          url: null,
          state: 'unknown',
        },
      ],
      setAt: '2026-01-02T03:04:05+00:00',
    },
    expected: false,
  },
])('validates $name in event items', ({ event, expected }) => {
  expect(isConversationResponse(response(event))).toEqual(expected)
})

it.each([
  {
    name: 'string IDs',
    confirmedQueuedPromptIds: ['fixture-message-id'],
    expected: true,
  },
  {
    name: 'non-string IDs',
    confirmedQueuedPromptIds: [42],
    expected: false,
  },
])(
  'validates $name for confirmed queued prompts',
  ({ confirmedQueuedPromptIds, expected }) => {
    expect(
      isConversationResponse({
        ...response({
          type: 'event',
          kind: 'system',
          text: 'A system event',
          failed: false,
        }),
        confirmedQueuedPromptIds,
      }),
    ).toEqual(expected)
  },
)

it.each([
  {
    name: 'inherited vibe mode',
    vibeMode: { mode: 'inherited', parentTitle: 'Fixture parent' },
    expected: true,
  },
  {
    name: 'vibe mode with a missing parent title',
    vibeMode: { mode: 'inherited' },
    expected: false,
  },
])('validates $name from the conversation API', ({ vibeMode, expected }) => {
  expect(
    isConversationResponse({
      messages: [],
      backgroundTasks: [],
      start: 0,
      total: 0,
      hasUnansweredProposal: false,
      activeQuestionIndex: null,
      vibeMode,
    }),
  ).toEqual(expected)
})

it.each([
  {
    name: 'a tree node with vibe mode',
    fields: { vibeMode: { mode: 'enabled' } },
    expected: true,
  },
  {
    name: 'a tree node without vibe mode',
    fields: {},
    expected: false,
  },
  {
    name: 'a tree node with a work type display',
    fields: {
      vibeMode: { mode: 'enabled' },
      workTypeDisplay: { icon: 'book', color: null },
    },
    expected: true,
  },
  {
    name: 'a tree node with a work type display missing its icon',
    fields: {
      vibeMode: { mode: 'enabled' },
      workTypeDisplay: { color: null },
    },
    expected: false,
  },
])('validates $name', ({ fields, expected }) => {
  expect(
    isSessionTreeResponse({
      revision: 7,
      sessions: [
        {
          id: 'fixture-session',
          parentId: null,
          category: 'in_progress',
          isActive: true,
          kind: null,
          title: 'Fixture session',
          preview: null,
          elapsedSeconds: 0,
          task: null,
          repo: 'sample/repo',
          ...fields,
          pullRequest: null,
        },
      ],
    }),
  ).toEqual(expected)
})

it('accepts narration and grouped thinking from the conversation API', () => {
  expect(
    isConversationResponse({
      messages: [
        {
          type: 'narration',
          text: 'I will inspect the fictional source.',
          thinkingDurationMs: 47,
        },
        {
          type: 'tool_summary',
          summary: 'Read ×1',
          operations: [
            {
              tool: 'Read',
              target: 'fixture/source.rs',
              failed: true,
              failure: {
                type: 'denied',
                title: 'Denied by hook',
                reason: 'fixture permission rule',
              },
            },
          ],
          items: [
            {
              type: 'thinking',
              text: 'Review the fictional request.',
              thinkingDurationMs: 63,
            },
            {
              type: 'tool_use',
              tool: 'Read',
              target: 'fixture/source.rs',
              failed: true,
              failure: {
                type: 'denied',
                title: 'Denied by hook',
                reason: 'fixture permission rule',
              },
            },
          ],
        },
        {
          type: 'tool_in_progress',
          tool: 'Read',
          target: 'fixture/source.rs',
          items: [
            {
              type: 'thinking',
              text: 'Review the fictional request.',
              thinkingDurationMs: 63,
            },
            {
              type: 'tool_use',
              tool: 'Read',
              target: 'fixture/source.rs',
              failed: false,
            },
          ],
        },
        {
          type: 'permission',
          tool: 'Read',
          description: '',
          items: [
            {
              type: 'thinking',
              text: 'Review the fictional request.',
            },
            {
              type: 'tool_use',
              tool: 'Read',
              failed: false,
            },
          ],
        },
      ],
      backgroundTasks: [],
      start: 0,
      total: 4,
      hasUnansweredProposal: false,
      activeQuestionIndex: null,
    }),
  ).toBe(true)
})

it.each([
  {
    name: 'a denied tool with an output field',
    message: response(
      groupedToolSummary([
        {
          type: 'tool_use',
          tool: 'Read',
          failed: true,
          failure: { type: 'denied', title: 'Denied', output: 'fixture' },
        },
      ]),
    ),
  },
  {
    name: 'a tool failure with a non-string title',
    message: response(
      groupedToolSummary([
        {
          type: 'tool_use',
          tool: 'Read',
          failed: true,
          failure: { type: 'failed', title: 42 },
        },
      ]),
    ),
  },
  {
    name: 'a tool use with a non-boolean failure state',
    message: response(
      groupedToolSummary([
        {
          type: 'tool_use',
          tool: 'Read',
          target: 'fixture/source.rs',
          failed: 'false',
        },
      ]),
    ),
  },
  {
    name: 'thinking with a negative duration',
    message: response(
      groupedToolSummary([
        {
          type: 'thinking',
          text: 'Review the fictional request.',
          thinkingDurationMs: -1,
        },
      ]),
    ),
  },
])('rejects grouped items with $name', ({ message }) => {
  expect(isConversationResponse(message)).toBe(false)
})

it('accepts an epoch response without an older cursor', () => {
  expect(
    isConversationResponse({
      ...response({ type: 'assistant', text: 'Fixture response.' }),
      epoch: 'fixture-epoch-amber',
      epochReset: true,
    }),
  ).toBe(true)
})

it.each([
  { name: 'a numeric epoch', field: 'epoch', value: 1 },
  { name: 'a numeric older cursor', field: 'olderCursor', value: 1 },
  { name: 'a null older cursor', field: 'olderCursor', value: null },
  { name: 'a string epoch reset flag', field: 'epochReset', value: 'true' },
])('rejects $name', ({ field, value }) => {
  expect(
    isConversationResponse({
      ...response({ type: 'assistant', text: 'Fixture response.' }),
      [field]: value,
    }),
  ).toBe(false)
})

it('accepts todo cards with completion metadata', () => {
  expect(
    isConversationResponse(
      response({
        type: 'todo',
        seq: 1,
        title: 'Check the page',
        detail: 'Open it on a phone.',
        completed: true,
        resolution: 'rejected',
        comment: 'Done',
      }),
    ),
  ).toBe(true)
})

it.each([
  {
    name: 'a string session end time',
    sessionEndedAt: '2026-11-21T14:32:00.000Z',
    expected: true,
  },
  {
    name: 'a numeric session end time',
    sessionEndedAt: 42,
    expected: false,
  },
])(
  'validates to-do session end times as $name',
  ({ sessionEndedAt, expected }) => {
    expect(
      isConversationResponse(
        response({
          type: 'todo',
          seq: 1,
          title: 'Check the page',
          detail: null,
          completed: true,
          resolution: 'withdrawn',
          comment: null,
          sessionEndedAt,
        }),
      ),
    ).toEqual(expected)
  },
)

it.each([
  {
    name: 'a string session end time',
    sessionEndedAt: '2026-11-21T14:32:00.000Z',
    expected: true,
  },
  {
    name: 'a numeric session end time',
    sessionEndedAt: 42,
    expected: false,
  },
])(
  'validates proposal session end times as $name',
  ({ sessionEndedAt, expected }) => {
    expect(
      isConversationResponse(
        response({
          type: 'proposal',
          seq: 1,
          title: 'Choose a setting',
          summary: null,
          options: [],
          answer: null,
          resolved: true,
          resolution: 'withdrawn',
          comment: null,
          sessionEndedAt,
        }),
      ),
    ).toEqual(expected)
  },
)

it('accepts a queued prompt ID on a delivered user message', () => {
  expect(
    isConversationResponse(
      response({
        type: 'user',
        text: 'A message',
        queuedPromptId: 'fixture-message-id',
      }),
    ),
  ).toBe(true)
})

it('rejects a non-string queued prompt ID on a delivered user message', () => {
  expect(
    isConversationResponse(
      response({
        type: 'user',
        text: 'A message',
        queuedPromptId: 1,
      }),
    ),
  ).toBe(false)
})

it('rejects todo cards with invalid completion state', () => {
  expect(
    isConversationResponse(
      response({
        type: 'todo',
        seq: 1,
        title: 'Check the page',
        detail: null,
        completed: 'yes',
        resolution: null,
        comment: null,
      }),
    ),
  ).toBe(false)
})

it('accepts a permission denial card from the conversation API', () => {
  expect(
    isConversationResponse(
      response({
        type: 'permission_denied',
        seq: 1,
        toolUseId: 'tool-call-example',
        tool: 'Bash',
        inputSummary: 'printf example',
        reason: '[Sensitive Operation]',
        retryable: true,
        resolved: false,
        resolution: null,
      }),
    ),
  ).toBe(true)
})

it('accepts a dismissed permission denial from the conversation API', () => {
  expect(
    isConversationResponse(
      response({
        type: 'permission_denied',
        seq: 1,
        toolUseId: 'tool-call-example',
        tool: 'Bash',
        inputSummary: 'printf example',
        reason: '[Sensitive Operation]',
        retryable: true,
        resolved: true,
        resolution: 'dismissed',
      }),
    ),
  ).toBe(true)
})

it('rejects permission denial cards with an invalid retry state', () => {
  expect(
    isConversationResponse(
      response({
        type: 'permission_denied',
        seq: 1,
        toolUseId: 'tool-call-example',
        tool: 'Bash',
        inputSummary: 'printf example',
        reason: null,
        retryable: 'yes',
        resolved: false,
        resolution: null,
      }),
    ),
  ).toBe(false)
})

it('rejects permission denial cards with an unknown resolution', () => {
  expect(
    isConversationResponse(
      response({
        type: 'permission_denied',
        seq: 1,
        toolUseId: 'tool-call-example',
        tool: 'Bash',
        inputSummary: 'printf example',
        reason: '[Sensitive Operation]',
        retryable: true,
        resolved: true,
        resolution: 'withdrawn',
      }),
    ),
  ).toBe(false)
})

it.each([
  {
    name: 'a caption and timestamp',
    message: fileAttachment({
      caption: 'Review this image.',
      timestamp: '2030-09-12T03:00:00Z',
    }),
  },
  {
    name: 'a null caption without a timestamp',
    message: fileAttachment(),
  },
])('accepts a file attachment with $name', ({ message }) => {
  expect(isConversationResponse(response(message))).toBe(true)
})

it.each([
  {
    name: 'files that are not an array',
    message: fileAttachment({ files: 'sample-layout.png' }),
  },
  {
    name: 'a file without a name',
    message: fileAttachment({ files: [{ ...validFile, name: undefined }] }),
  },
  {
    name: 'a file with a non-string source',
    message: fileAttachment({ files: [{ ...validFile, source: 1 }] }),
  },
  {
    name: 'a file without a size',
    message: fileAttachment({ files: [{ ...validFile, size: undefined }] }),
  },
  {
    name: 'a file with a non-boolean image flag',
    message: fileAttachment({ files: [{ ...validFile, isImage: 'yes' }] }),
  },
  {
    name: 'a file with a negative size',
    message: fileAttachment({ files: [{ ...validFile, size: -1 }] }),
  },
  {
    name: 'a file with a non-boolean availability flag',
    message: fileAttachment({ files: [{ ...validFile, available: 1 }] }),
  },
  {
    name: 'a file with an unknown preview type',
    message: fileAttachment({
      files: [{ ...validFile, previewType: 'script' }],
    }),
  },
  {
    name: 'a missing caption',
    message: fileAttachment({ caption: undefined }),
  },
  {
    name: 'a non-string, non-null caption',
    message: fileAttachment({ caption: 1 }),
  },
  {
    name: 'a non-string timestamp',
    message: fileAttachment({ timestamp: 1 }),
  },
])('rejects a file attachment with $name', ({ message }) => {
  expect(isConversationResponse(response(message))).toBe(false)
})

const todoResolution = {
  seq: 2,
  title: 'Check the page',
  resolution: 'rejected',
  comment: 'No longer needed.',
}

it.each([
  { name: 'a rejection', todo: todoResolution, expected: true },
  {
    name: 'a completion without a comment',
    todo: { ...todoResolution, resolution: 'completed', comment: null },
    expected: true,
  },
  {
    name: 'a withdrawal',
    todo: { ...todoResolution, resolution: 'withdrawn' },
    expected: false,
  },
  {
    name: 'a record without a title',
    todo: { ...todoResolution, title: undefined },
    expected: false,
  },
  { name: 'null', todo: null, expected: false },
])('validates the to-do of an event item: $name', ({ todo, expected }) => {
  expect(
    isConversationResponse(
      response({
        type: 'event',
        kind: 'armyknife',
        text: 'The user rejected the to-do: Check the page.',
        failed: false,
        todo,
      }),
    ),
  ).toEqual(expected)
})

it.each([
  { name: 'names', files: ['sample.csv'], expected: true },
  { name: 'a number', files: [1], expected: false },
  { name: 'a single name', files: 'sample.csv', expected: false },
])('validates the files of an event item: $name', ({ files, expected }) => {
  expect(
    isConversationResponse(
      response({
        type: 'event',
        kind: 'armyknife',
        text: 'The user rejected the to-do: Check the page.',
        failed: false,
        todo: todoResolution,
        files,
      }),
    ),
  ).toEqual(expected)
})

const proposalAnswer = {
  seq: 4,
  title: 'Pick a format',
  choice: 'Format A',
  comment: 'Keep it simple.',
}

it.each([
  { name: 'a choice and a comment', answer: proposalAnswer, expected: true },
  {
    name: 'neither a choice nor a comment',
    answer: { ...proposalAnswer, choice: null, comment: null },
    expected: true,
  },
  {
    name: 'file names',
    answer: { ...proposalAnswer, files: ['sample.csv'] },
    expected: true,
  },
  {
    name: 'no title',
    answer: { ...proposalAnswer, title: undefined },
    expected: false,
  },
  {
    name: 'a numeric choice',
    answer: { ...proposalAnswer, choice: 1 },
    expected: false,
  },
  {
    name: 'a single file name',
    answer: { ...proposalAnswer, files: 'sample.csv' },
    expected: false,
  },
])('validates the answer of a user item: $name', ({ answer, expected }) => {
  expect(
    isConversationResponse(
      response({
        type: 'user',
        text: 'proposal-4 Pick a format chose Format A',
        proposalAnswer: answer,
      }),
    ),
  ).toEqual(expected)
})
