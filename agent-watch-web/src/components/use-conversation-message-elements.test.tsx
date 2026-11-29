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
    },
    start: 17,
    sessionCategory: 'in_progress',
    sessionId: 'fixture-session',
    isCompacting: false,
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
    sessions: [],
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
      (element) => element.props.imageSources ?? null,
    ),
  })
  return null
}

function UndeliveredMessageGroupingProbe({
  onSnapshot,
}: {
  onSnapshot: (value: unknown) => void
}) {
  const conversation = useConversationMessageElements({
    messages: undeliveredMessages,
    start: 0,
    sessionCategory: 'in_progress',
    sessionId: 'fixture-session',
    isCompacting: false,
    sessionEngine: 'claude',
    actions: {
      message: false,
      answerQuestion: false,
      resume: true,
      interrupt: false,
      openInTerminal: false,
      rewind: false,
    },
    actionsReady: true,
    isMobile: false,
    isSessionResuming: false,
    onAction: () => Promise.resolve(true),
    onOpenInTerminal: () => undefined,
    openInTerminalStatus: null,
    onSelectSession: () => undefined,
    pendingActions: {},
    sessions: [],
    now: new Date('2030-01-02T03:04:05.000Z'),
    isSessionEnded: true,
    undeliveredPromptActions: {
      resend: () => {},
      discard: () => {},
      getBusyAction: () => null,
      getError: () => undefined,
    },
  })

  onSnapshot(
    conversation.elements.map((element) => ({
      state: element.props.undelivered?.state ?? 'no',
      count: element.props.undelivered?.count ?? null,
      messageIds: element.props.undelivered?.messageIds ?? [],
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
    indices: [17, 18],
    imageSources: [
      null,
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
    { state: 'grouped', count: 2, messageIds: [] },
    {
      state: 'resumeResend',
      count: 2,
      messageIds: ['fixture-first-message-id', 'fixture-second-message-id'],
    },
  ])
})
