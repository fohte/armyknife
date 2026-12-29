import { renderToStaticMarkup } from 'react-dom/server'
import { expect, it } from 'vitest'

import { useConversationMessageElements } from '#components/use-conversation-message-elements'
import type { ChatItem } from '#types'

const localImagePath = '/Users/guest/screenshot.png'
const servedImageSource =
  '/api/sessions/fixture-session/answer-images/fixture-image'

const messages: ChatItem[] = [
  { type: 'assistant', text: 'Earlier message.' },
  {
    type: 'todo',
    seq: 1,
    title: 'Review the draft',
    detail: `![](${localImagePath})`,
    completed: false,
    resolution: null,
    comment: null,
  },
  {
    type: 'event',
    kind: 'armyknife',
    text: 'The user rejected the to-do: Review the draft.',
    failed: false,
    todo: {
      seq: 1,
      title: 'Review the draft',
      resolution: 'rejected',
      comment: `![](${localImagePath})`,
    },
  },
]

const undeliveredMessages: ChatItem[] = [
  {
    type: 'queued_user',
    queuedPromptId: 'fixture-first-message-id',
    undelivered: true,
    content: [{ type: 'text', text: 'First message.' }],
  },
  {
    type: 'queued_user',
    queuedPromptId: 'fixture-second-message-id',
    undelivered: true,
    content: [{ type: 'text', text: 'Second message.' }],
  },
]

function MessageImageSourceProbe({
  onSnapshot,
}: {
  onSnapshot: (value: unknown) => void
}) {
  const conversation = useConversationMessageElements({
    messages,
    messageImageSources: {
      '18': { [localImagePath]: servedImageSource },
      '19': { [localImagePath]: servedImageSource },
    },
    start: 17,
    sessionCategory: 'in_progress',
    sessionId: 'fixture-session',
    compactingStartedAt: undefined,
    sessionEngine: 'claude',
    actions: null,
    actionsReady: true,
    isMobile: false,
    isSessionResuming: false,
    onAction: () => Promise.resolve(true),
    onOpenInTerminal: () => undefined,
    openInTerminalStatus: null,
    onSelectSession: () => undefined,
    pendingActions: {},
    now: new Date('2030-01-02T03:04:05.000Z'),
    isSessionEnded: false,
    undeliveredPromptActions: {
      resend: () => {},
      discard: () => {},
      getBusyAction: () => null,
      getError: () => undefined,
    },
  })

  onSnapshot({
    indices: conversation.conversationMessageIndices,
    imageSources: conversation.elements.map(
      (element) => element?.props.imageSources ?? null,
    ),
  })
  return null
}

function UndeliveredMessageGroupingProbe({
  onSnapshot,
  actionsReady = true,
  isSessionEnded = true,
  isSessionResuming = false,
  startup,
}: {
  onSnapshot: (value: unknown) => void
  actionsReady?: boolean
  isSessionEnded?: boolean
  isSessionResuming?: boolean
  startup?: 'pending' | 'stuck'
}) {
  const conversation = useConversationMessageElements({
    messages: undeliveredMessages,
    start: 0,
    sessionCategory: 'in_progress',
    sessionId: 'fixture-session',
    compactingStartedAt: undefined,
    sessionEngine: 'claude',
    actions: {
      message: false,
      answerQuestion: false,
      resume: true,
      ...(startup === undefined ? {} : { startup }),
      interrupt: false,
      openInTerminal: false,
      rewind: false,
    },
    actionsReady,
    isMobile: false,
    isSessionResuming,
    onAction: () => Promise.resolve(true),
    onOpenInTerminal: () => undefined,
    openInTerminalStatus: null,
    onSelectSession: () => undefined,
    pendingActions: {},
    now: new Date('2030-01-02T03:04:05.000Z'),
    isSessionEnded,
    undeliveredPromptActions: {
      resend: () => {},
      discard: () => {},
      getBusyAction: () => null,
      getError: () => undefined,
    },
  })

  onSnapshot(
    conversation.elements.map((element) => ({
      state: element?.props.undelivered?.state ?? 'no',
      count: element?.props.undelivered?.count ?? null,
      messageIds: element?.props.undelivered?.messageIds ?? [],
      actionsReady: element?.props.undelivered?.actionsReady ?? null,
      canResume: element?.props.undelivered?.canResume ?? null,
    })),
  )
  return null
}

it('routes a card image map from its absolute conversation index', () => {
  let snapshot: unknown
  renderToStaticMarkup(
    <MessageImageSourceProbe
      onSnapshot={(value) => {
        snapshot = value
      }}
    />,
  )
  expect(snapshot).toEqual({
    indices: [17, 18, 19],
    imageSources: [
      null,
      {
        [localImagePath]: servedImageSource,
      },
      {
        [localImagePath]: servedImageSource,
      },
    ],
  })
})

it('groups consecutive undelivered messages under the final message', () => {
  let snapshot: unknown
  renderToStaticMarkup(
    <UndeliveredMessageGroupingProbe
      onSnapshot={(value) => {
        snapshot = value
      }}
    />,
  )
  expect(snapshot).toEqual([
    {
      state: 'grouped',
      count: 2,
      messageIds: [],
      actionsReady: true,
      canResume: true,
    },
    {
      state: 'resumeResend',
      count: 2,
      messageIds: ['fixture-first-message-id', 'fixture-second-message-id'],
      actionsReady: true,
      canResume: true,
    },
  ])
})

it('disables resend while an ended session is resuming', () => {
  let snapshot: unknown
  renderToStaticMarkup(
    <UndeliveredMessageGroupingProbe
      isSessionEnded={false}
      isSessionResuming
      onSnapshot={(value) => {
        snapshot = value
      }}
    />,
  )

  expect(snapshot).toEqual([
    {
      state: 'grouped',
      count: 2,
      messageIds: [],
      actionsReady: false,
      canResume: true,
    },
    {
      state: 'resend',
      count: 2,
      messageIds: ['fixture-first-message-id', 'fixture-second-message-id'],
      actionsReady: false,
      canResume: true,
    },
  ])
})

it('keeps a stuck resume from starting another undelivered resume', () => {
  let snapshot: unknown
  renderToStaticMarkup(
    <UndeliveredMessageGroupingProbe
      startup="stuck"
      onSnapshot={(value) => {
        snapshot = value
      }}
    />,
  )

  expect(snapshot).toEqual([
    {
      state: 'grouped',
      count: 2,
      messageIds: [],
      actionsReady: true,
      canResume: false,
    },
    {
      state: 'resumeResend',
      count: 2,
      messageIds: ['fixture-first-message-id', 'fixture-second-message-id'],
      actionsReady: true,
      canResume: false,
    },
  ])
})
