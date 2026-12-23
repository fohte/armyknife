import { expect, it } from 'vitest'

import {
  findCardKeys,
  leadingCardKey,
  referenceFromUrl,
  remarkLinkReferences,
  splitReferences,
  withoutRepeatedTitle,
} from '#components/markdown-references'

const firstId = 'aaaaaaaa-1111-4111-8111-aaaaaaaaaaaa'
const secondId = 'bbbbbbbb-2222-4222-8222-bbbbbbbbbbbb'
const unknownId = 'cccccccc-3333-4333-8333-cccccccccccc'
const scope = { sessionIds: new Set([firstId, secondId]) }

it.each([
  {
    name: 'known session IDs, keeping their written case',
    value: `see ${firstId.toUpperCase()} and ${secondId}.`,
    expected: [
      { reference: null, text: 'see ' },
      {
        reference: { kind: 'session', sessionId: firstId.toUpperCase() },
        text: firstId.toUpperCase(),
      },
      { reference: null, text: ' and ' },
      {
        reference: { kind: 'session', sessionId: secondId },
        text: secondId,
      },
      { reference: null, text: '.' },
    ],
  },
  {
    name: 'an unknown session ID',
    value: `see ${unknownId}`,
    expected: [{ reference: null, text: `see ${unknownId}` }],
  },
  {
    name: 'a session ID preceded by a hex digit',
    value: `0${firstId}`,
    expected: [{ reference: null, text: `0${firstId}` }],
  },
  {
    name: 'a session ID followed by a hex digit',
    value: `${firstId}0`,
    expected: [{ reference: null, text: `${firstId}0` }],
  },
])('splits $name', ({ value, expected }) => {
  expect(splitReferences(value, scope)).toEqual(expected)
})

const itemScope = {
  sessionIds: new Set([firstId]),
  taskNumbers: new Set(['1', '12']),
  githubReferences: new Set([
    'example-org/sample#12',
    'to/file#12',
    'tq-1/sample#12',
  ]),
}

it.each([
  {
    name: 'tasks, keeping their written text',
    value: 'TQ-12, tq-0012 and タスクtq-1.',
    expected: [
      {
        reference: { kind: 'task', text: 'TQ-12', number: '12' },
        text: 'TQ-12',
      },
      { reference: null, text: ', ' },
      {
        reference: { kind: 'task', text: 'tq-0012', number: '12' },
        text: 'tq-0012',
      },
      { reference: null, text: ' and タスク' },
      { reference: { kind: 'task', text: 'tq-1', number: '1' }, text: 'tq-1' },
      { reference: null, text: '.' },
    ],
  },
  {
    name: 'no task within a word, a path or a URL, nor another spelling',
    value:
      'xtq-1 path/tq-1 tq-1-a tq-12a https://example.com/?q=tq-1 tq 12 #12',
    expected: [
      {
        reference: null,
        text: 'xtq-1 path/tq-1 tq-1-a tq-12a https://example.com/?q=tq-1 tq 12 #12',
      },
    ],
  },
  {
    name: 'a GitHub reference, but none within a path or a URL',
    value:
      'Example-Org/sample#12 path/to/file#12 https://github.com/example-org/sample#12',
    expected: [
      {
        reference: { kind: 'github', text: 'Example-Org/sample#12' },
        text: 'Example-Org/sample#12',
      },
      {
        reference: null,
        text: ' path/to/file#12 https://github.com/example-org/sample#12',
      },
    ],
  },
  {
    name: 'the longer of a task and a GitHub reference that start together',
    value: 'tq-1/sample#12',
    expected: [
      {
        reference: { kind: 'github', text: 'tq-1/sample#12' },
        text: 'tq-1/sample#12',
      },
    ],
  },
])('splits $name', ({ value, expected }) => {
  expect(splitReferences(value, itemScope)).toEqual(expected)
})

it('marks the tasks and GitHub items that a message mentions again', () => {
  const text = (value: string) => ({ type: 'text', value })
  const link = (url: string, value: string) => ({
    type: 'link',
    url: `https://watch-reference.invalid/${url}`,
    children: [text(value)],
  })
  const tree = {
    type: 'root',
    children: [
      {
        type: 'paragraph',
        children: [text(`tq-1 example-org/sample#12 ${firstId}`)],
      },
      {
        type: 'paragraph',
        children: [text(`TQ-01 Example-Org/sample#12 ${firstId}`)],
      },
    ],
  }

  remarkLinkReferences(itemScope)(tree)

  expect(tree).toEqual({
    type: 'root',
    children: [
      {
        type: 'paragraph',
        children: [
          link('tq-1', 'tq-1'),
          text(' '),
          link('example-org/sample#12', 'example-org/sample#12'),
          text(' '),
          link(firstId, firstId),
        ],
      },
      {
        type: 'paragraph',
        children: [
          link('!TQ-01', 'TQ-01'),
          text(' '),
          link('!Example-Org/sample#12', 'Example-Org/sample#12'),
          text(' '),
          link(firstId, firstId),
        ],
      },
    ],
  })
})

it.each([
  {
    name: 'a known target',
    url: `https://watch-reference.invalid/${firstId}`,
    expected: { kind: 'session', sessionId: firstId },
  },
  {
    name: 'an unknown target',
    url: `https://watch-reference.invalid/${unknownId}`,
    expected: null,
  },
  {
    name: 'a target followed by other text',
    url: `https://watch-reference.invalid/${firstId}/more`,
    expected: null,
  },
  {
    name: 'an ordinary URL',
    url: `https://example.invalid/${firstId}`,
    expected: undefined,
  },
])('reads a reference URL with $name', ({ url, expected }) => {
  expect(referenceFromUrl(url, scope)).toEqual(expected)
})

const cardScope = {
  sessionIds: new Set([firstId, secondId]),
  cardKeys: new Set([`${firstId}/proposal-4`, `${secondId}/todo-2`]),
  writerId: firstId,
}

const card = (
  text: string,
  sessionId: string,
  type: 'proposal' | 'todo',
  seq: number,
) => ({ reference: { kind: 'card', text, sessionId, type, seq }, text })

it.each([
  {
    name: 'cards of the writer and of a written session',
    value: `proposal-4, ${secondId.toUpperCase()}/todo-2 and は proposal-4.`,
    expected: [
      card('proposal-4', firstId, 'proposal', 4),
      { reference: null, text: ', ' },
      card(`${secondId.toUpperCase()}/todo-2`, secondId, 'todo', 2),
      { reference: null, text: ' and は ' },
      card('proposal-4', firstId, 'proposal', 4),
      { reference: null, text: '.' },
    ],
  },
  {
    name: 'no card within a word, a path or a URL, nor another spelling',
    value:
      'xproposal-4 path/proposal-4 proposal-4-a proposal-4a proposal-04 proposal 4 Proposal-4 https://example.com/?q=proposal-4',
    expected: [
      {
        reference: null,
        text: 'xproposal-4 path/proposal-4 proposal-4-a proposal-4a proposal-04 proposal 4 Proposal-4 https://example.com/?q=proposal-4',
      },
    ],
  },
  {
    name: 'only the session of a card that is not there',
    value: `${secondId}/proposal-4`,
    expected: [
      { reference: { kind: 'session', sessionId: secondId }, text: secondId },
      { reference: null, text: '/proposal-4' },
    ],
  },
])('splits $name', ({ value, expected }) => {
  expect(splitReferences(value, cardScope)).toEqual(expected)
})

it('links no card without a session ID when the writer is unknown', () => {
  expect(
    splitReferences(`proposal-4 ${secondId}/todo-2`, {
      ...cardScope,
      writerId: null,
    }),
  ).toEqual([
    { reference: null, text: 'proposal-4 ' },
    card(`${secondId}/todo-2`, secondId, 'todo', 2),
  ])
})

it.each([
  {
    name: 'of the writer and of a named session',
    writerId: firstId,
    expected: [`${firstId}/proposal-4`, `${secondId}/todo-2`],
  },
  {
    name: 'of a named session only when the writer is unknown',
    writerId: null,
    expected: [`${secondId}/todo-2`],
  },
])('finds the card keys $name', ({ writerId, expected }) => {
  expect(findCardKeys(`proposal-4 and ${secondId}/todo-2`, writerId)).toEqual(
    expected,
  )
})

it.each([
  {
    name: 'one that starts it',
    value: 'todo-2 is ready',
    expected: `${firstId}/todo-2`,
  },
  { name: 'none further in', value: 'see todo-2', expected: null },
])('finds the card that leads a text: $name', ({ value, expected }) => {
  expect(leadingCardKey(value, firstId)).toEqual(expected)
})

it.each([
  {
    name: 'before what was chosen',
    value: 'proposal-4 Pick a color chose Blue',
    expected: 'proposal-4 chose Blue',
  },
  {
    name: 'before a colon and a comment',
    value: 'proposal-4 Pick a color: none fit.\n\nTry green.',
    expected: 'proposal-4: none fit.\n\nTry green.',
  },
  {
    name: 'at the end of the message',
    value: `${firstId}/proposal-4 Pick a color`,
    expected: `${firstId}/proposal-4`,
  },
  {
    name: 'but not one that runs on into other words',
    value: 'proposal-4 Pick a colorful one',
    expected: 'proposal-4 Pick a colorful one',
  },
  {
    name: 'but not one after a later reference',
    value: 'see proposal-4 Pick a color',
    expected: 'see proposal-4 Pick a color',
  },
])('drops the repeated title $name', ({ value, expected }) => {
  expect(withoutRepeatedTitle(value, 'Pick a color')).toEqual(expected)
})

it('marks a card that a message mentions again, however it is written', () => {
  const text = (value: string) => ({ type: 'text', value })
  const link = (url: string, value: string) => ({
    type: 'link',
    url: `https://watch-reference.invalid/${url}`,
    children: [text(value)],
  })
  const tree = {
    type: 'root',
    children: [
      {
        type: 'paragraph',
        children: [text(`proposal-4 ${firstId}/proposal-4`)],
      },
    ],
  }

  remarkLinkReferences(cardScope)(tree)

  expect(tree).toEqual({
    type: 'root',
    children: [
      {
        type: 'paragraph',
        children: [
          link('proposal-4', 'proposal-4'),
          text(' '),
          link(`!${firstId}/proposal-4`, `${firstId}/proposal-4`),
        ],
      },
    ],
  })
})
