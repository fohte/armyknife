import { describe, expect, it } from 'vitest'

import {
  advanceOwnMessageList,
  ownEntries,
  type OwnMessageList,
} from '#components/own-message-list'
import type { ChatItem, ConversationResponse } from '#types'

// The messages in `[first, end)`, where the ones at even positions are the
// user's own.
function conversation(
  first: number,
  end: number,
  counting: { head: number; epoch?: string; epochReset?: boolean },
): ConversationResponse {
  return {
    messages: Array.from({ length: end - first }, (_, offset): ChatItem => {
      const position = first + offset
      return {
        type: position % 2 === 0 ? 'user' : 'assistant',
        id: `fixture-message-${String(position)}`,
        text: 'A message.',
      }
    }),
    backgroundTasks: [],
    start: first - counting.head,
    total: end - counting.head,
    hasUnansweredProposal: false,
    activeQuestionIndex: null,
    ...(counting.epoch === undefined ? {} : { epoch: counting.epoch }),
    ...(counting.epochReset === undefined
      ? {}
      : { epochReset: counting.epochReset }),
  }
}

function entry(position: number) {
  return {
    id: `fixture-message-${String(position)}`,
    index: position,
    text: 'A message.',
  }
}

// Every own message the list stands for, the loaded ones included.
function positions(list: OwnMessageList | null) {
  if (list === null) return null
  const { head, prefix, conversation } = list
  return [
    ...prefix,
    ...ownEntries(conversation.messages, head, conversation.start),
  ].map(({ index }) => index)
}

const claudeFrom = (head: number) => ({
  head,
  epoch: `fixture-epoch-${String(head)}`,
})
const codex = { head: 0 }

describe('ownEntries', () => {
  it('gives no time to a message the agent has not read', () => {
    const queued: ChatItem = {
      type: 'queued_user',
      content: [{ type: 'text', text: 'A message.' }],
      queuedPromptId: 'fixture-prompt',
      timestamp: '2020-01-02T11:30:00.000Z',
    }
    const shared = {
      queuedPromptId: 'fixture-prompt',
      text: 'A message.',
    }

    expect(
      ownEntries([queued, { ...queued, undelivered: true }], 0, 0),
    ).toEqual([
      { ...shared, index: 0, displayIndex: 0 },
      {
        ...shared,
        index: 1,
        displayIndex: 1,
        timestamp: '2020-01-02T11:30:00.000Z',
      },
    ])
  })
})

describe('advanceOwnMessageList', () => {
  it.each([
    {
      change: 'an older page of a Claude session',
      list: {
        head: 6,
        prefix: [entry(0), entry(2), entry(4)],
        conversation: conversation(6, 10, claudeFrom(6)),
      },
      next: conversation(3, 10, claudeFrom(3)),
      expected: { head: 3, positions: [0, 2, 4, 6, 8] },
    },
    {
      change: 'an older page of a Codex session',
      list: {
        head: 6,
        prefix: [entry(0), entry(2), entry(4)],
        conversation: conversation(6, 10, codex),
      },
      next: conversation(3, 10, codex),
      expected: { head: 3, positions: [0, 2, 4, 6, 8] },
    },
    {
      change: 'pruning a Claude session',
      list: {
        head: 3,
        prefix: [entry(0), entry(2)],
        conversation: conversation(3, 10, claudeFrom(3)),
      },
      next: conversation(7, 10, claudeFrom(3)),
      expected: { head: 7, positions: [0, 2, 4, 6, 8] },
    },
    {
      change: 'pruning a Codex session',
      list: {
        head: 3,
        prefix: [entry(0), entry(2)],
        conversation: conversation(3, 10, codex),
      },
      next: conversation(7, 10, codex),
      expected: { head: 7, positions: [0, 2, 4, 6, 8] },
    },
    {
      change: 'new messages',
      list: {
        head: 6,
        prefix: [entry(0), entry(2), entry(4)],
        conversation: conversation(6, 10, claudeFrom(6)),
      },
      next: conversation(6, 11, claudeFrom(6)),
      expected: { head: 6, positions: [0, 2, 4, 6, 8, 10] },
    },
  ])(
    'holds every own message once after $change',
    ({ list, next, expected }) => {
      const advanced = advanceOwnMessageList(list, next)

      const actual = () => ({
        head: advanced?.head,
        positions: positions(advanced),
      })
      expect(actual()).toEqual(expected)
    },
  )

  it.each([
    {
      change: 'new messages',
      head: 6,
      next: conversation(6, 11, claudeFrom(6)),
    },
    {
      change: 'an older page that holds nothing of the prefix',
      head: 6,
      next: conversation(5, 10, claudeFrom(5)),
    },
    {
      change: 'dropping a reply',
      head: 7,
      next: conversation(8, 11, claudeFrom(7)),
    },
  ])('keeps the same prefix after $change', ({ head, next }) => {
    const list = {
      head,
      prefix: [entry(0)],
      conversation: conversation(head, 10, claudeFrom(head)),
    }

    expect(advanceOwnMessageList(list, next)?.prefix).toBe(list.prefix)
  })

  it.each([
    {
      change: 'the messages were replaced',
      next: conversation(0, 2, { ...claudeFrom(0), epochReset: true }),
    },
    {
      change: 'more was dropped than was held',
      next: conversation(15, 20, claudeFrom(6)),
    },
  ])('asks for the list again when $change', ({ next }) => {
    const list = {
      head: 6,
      prefix: [],
      conversation: conversation(6, 10, claudeFrom(6)),
    }

    expect(advanceOwnMessageList(list, next)).toEqual(null)
  })
})
