import { describe, expect, it } from 'vitest'

import {
  findInboxItemContent,
  type InboxItemContent,
} from '#components/inbox-item-content'
import type { ChatItem, ConversationResponse, WaitingItem } from '#types'

const question = (requestId: string): ChatItem => ({
  type: 'question',
  requestId,
  questions: [],
})
const permission: ChatItem = {
  type: 'permission',
  requestId: 'permission-request',
  tool: 'Bash',
  description: '',
}
const reply: Extract<ChatItem, { type: 'assistant' }> = {
  type: 'assistant',
  text: 'Added the retry limit.',
}
const imageSources = { 'sample.png': 'sample-source' }

const conversation: ConversationResponse = {
  messages: [
    question('first-request'),
    question('second-request'),
    permission,
    reply,
  ],
  messageImageSources: { '13': imageSources },
  backgroundTasks: [],
  start: 10,
  total: 14,
  hasUnansweredProposal: false,
  activeQuestionIndex: null,
}

const latestReply = { message: reply, imageSources }

describe('findInboxItemContent', () => {
  it.each<{
    name: string
    waiting: Omit<WaitingItem, 'since'>
    card: InboxItemContent['card']
  }>([
    {
      name: 'picks the question of the request',
      waiting: { kind: 'Question', requestId: 'first-request' },
      card: { message: question('first-request') },
    },
    {
      name: 'picks the permission request of an approval',
      waiting: { kind: 'Approve', requestId: 'permission-request' },
      card: { message: permission },
    },
    {
      name: 'picks the permission request of a plan',
      waiting: { kind: 'Plan', requestId: 'permission-request' },
      card: { message: permission },
    },
    {
      name: 'picks the last question for a question without a request ID',
      waiting: { kind: 'Question' },
      card: { message: question('second-request') },
    },
    {
      name: 'has no card for an approval without a request ID',
      waiting: { kind: 'Approve' },
      card: null,
    },
  ])('$name', ({ waiting, card }) => {
    expect(
      findInboxItemContent(conversation, {
        since: '2020-01-01T00:00:00.000Z',
        ...waiting,
      }),
    ).toEqual({ card, latestReply })
  })

  it.each<{ name: string; message: ChatItem }>([
    {
      name: 'answered',
      message: {
        type: 'question',
        questions: [
          {
            question: 'Which sample region?',
            choices: [],
            multi_select: false,
            answer: 'East',
          },
        ],
      },
    },
    {
      name: 'cancelled',
      message: { type: 'question', cancelled: true, questions: [] },
    },
  ])(
    'has no card for a question without a request ID that is $name',
    ({ message }) => {
      expect(
        findInboxItemContent(
          { ...conversation, messages: [message] },
          { kind: 'Question', since: '2020-01-01T00:00:00.000Z' },
        ),
      ).toEqual({ card: null, latestReply: null })
    },
  )
})
