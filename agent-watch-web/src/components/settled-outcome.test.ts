import { describe, expect, it } from 'vitest'

import { settledOutcome } from '#components/settled-outcome'
import type { ChatItem } from '#types'

const knownAt = '2020-01-01T10:20:00.000Z'

function question(
  answers: readonly (string | null)[],
): Extract<ChatItem, { type: 'question' }> {
  return {
    type: 'question',
    cancelled: answers.includes(null),
    questions: answers.map((answer, index) => ({
      question: `Sample question ${String(index + 1)}?`,
      choices: [],
      multi_select: false,
      answer,
    })),
  }
}

describe('settledOutcome', () => {
  it.each([
    { name: 'a review', kind: 'Review', word: 'reviewed' },
    { name: 'an error', kind: 'Error', word: 'resumed' },
    { name: 'an approval', kind: 'Approve', word: 'answered' },
    { name: 'a plan', kind: 'Plan', word: 'answered' },
  ])('names how $name ended', ({ kind, word }) => {
    expect(settledOutcome({ kind, knownAt })).toEqual({
      kind,
      word,
      at: knownAt,
      card: { choice: null, answers: null },
    })
  })

  it.each([
    { kind: 'Approve', result: 'approved' },
    { kind: 'Approve', result: 'rejected' },
    { kind: 'Plan', result: 'no answer' },
  ] as const)(
    'says that $kind ended as $result, at the recorded time',
    ({ kind, result }) => {
      const settledAt = '2020-01-01T09:00:00.000Z'

      expect(
        settledOutcome({
          kind,
          permission: {
            requestId: 'sample-request',
            outcome: result,
            settledAt,
          },
          knownAt,
        }),
      ).toEqual({
        kind,
        word: result,
        at: settledAt,
        card: { choice: null, answers: null },
      })
    },
  )

  it.each([
    {
      name: 'every question answered',
      answers: ['East', 'Small'],
      word: 'answered',
      detail: 'East, Small',
    },
    {
      name: 'only some questions answered',
      answers: ['East', null],
      word: 'answered',
      detail: 'East',
    },
  ])('lists the answers with $name', ({ answers, word, detail }) => {
    expect(
      settledOutcome({
        kind: 'Question',
        question: question(answers),
        knownAt,
      }),
    ).toEqual({
      kind: 'Question',
      word,
      at: knownAt,
      detail,
      card: { choice: null, answers },
    })
  })

  it.each([
    {
      name: 'says a card was withdrawn',
      state: 'withdrawn' as const,
      word: 'withdrawn',
      at: '2020-01-01T09:00:00.000Z',
    },
    {
      name: 'ignores a card read before it was resolved',
      state: 'waiting' as const,
      word: 'done',
      at: knownAt,
    },
  ])('$name', ({ state, word, at }) => {
    expect(
      settledOutcome({
        kind: 'Todo',
        card: {
          reference: 'a/todo-1',
          title: 'Check the sample logs',
          state,
          resolvedAt: '2020-01-01T09:00:00.000Z',
        },
        knownAt,
      }),
    ).toEqual({
      kind: 'To-do',
      word,
      at,
      card: { choice: null, answers: null },
    })
  })
})
