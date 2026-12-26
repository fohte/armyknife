import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import type { MarkdownNode } from '#components/markdown-message-types'
import {
  findCardKeys,
  findTaskNumbers,
  findTaskUrlIds,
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

const pullUrl = 'https://github.com/Example-Org/sample/pull/12'
const textNode = (value: string) => ({ type: 'text', value })
const linkNode = (url: string, ...children: MarkdownNode[]) => ({
  type: 'link',
  url,
  children,
})
const replacement = linkNode(
  'https://watch-reference.invalid/Example-Org/sample#12',
  textNode('Example-Org/sample#12'),
)

const taskId = '0198c0de-0000-7000-8000-00000000000a'
const taskIdUrl = `https://tq.fohte.net/tasks/${taskId}`
const missingTaskId = '0198c0de-0000-7000-8000-00000000000b'

function transform(
  node: MarkdownNode,
  { asWritten = false, writerId = null as string | null } = {},
) {
  const tree = {
    type: 'root',
    children: [{ type: 'paragraph', children: [structuredClone(node)] }],
  }
  remarkLinkReferences({
    ...itemScope,
    tasksById: new Map([
      [taskId, { number: 12 }],
      // A number whose task the lookup of details does not have.
      [missingTaskId, { number: 999 }],
    ]),
    cardKeys: new Set([`${firstId}/proposal-4`, `${firstId}/todo-2`]),
    asWritten,
    writerId,
  })(tree)
  return tree.children[0]?.children
}

it('leaves a link around an image in a document as it is', () => {
  const node = linkNode(pullUrl, {
    type: 'strong',
    children: [{ type: 'image', url: 'https://example.invalid/badge.png' }],
  })

  expect(transform(node, { asWritten: true })).toEqual([node])
})

it.each([
  '#12',
  '12',
  'PR #12',
  'sample #12',
  'sample の PR 12',
  'PR 12 (example-org/sample)',
  'Issue（#12）',
  'pull request example-org/sample#12',
  pullUrl,
])('replaces a link labeled %s with the reference', (label) => {
  expect(transform(linkNode(pullUrl, textNode(label)))).toEqual([replacement])
})

it.each([
  { name: 'other words', label: textNode('the fix in #12') },
  { name: 'another number', label: textNode('#123') },
  {
    name: 'an image',
    label: { type: 'image', url: 'https://example.invalid/badge.png' },
  },
])('keeps a label with $name before the reference', ({ label }) => {
  expect(transform(linkNode(pullUrl, label))).toEqual([
    label,
    textNode(' '),
    replacement,
  ])
})

it('keeps the code in a label that stays as code with no link', () => {
  const code = { type: 'inlineCode', value: 'retry()' }

  expect(transform(linkNode(pullUrl, code))).toEqual([
    { ...code, data: { hProperties: { 'data-plain': true } } },
    textNode(' '),
    replacement,
  ])
})

it.each([
  {
    name: 'a link to a comment',
    node: linkNode(`${pullUrl}#issuecomment-1`, textNode('#12')),
  },
  {
    name: 'a link to the changed files',
    node: linkNode(`${pullUrl}/files`, textNode('#12')),
  },
  {
    name: 'a link with a query',
    node: linkNode(`${pullUrl}?tab=files`, textNode('#12')),
  },
  {
    name: 'a link to an unknown pull request',
    node: linkNode(
      'https://github.com/example-org/sample/pull/999',
      textNode('#999'),
    ),
  },
  {
    name: 'a reference-style link',
    node: {
      type: 'linkReference',
      identifier: 'pr',
      children: [textNode('#12')],
    },
  },
  {
    name: 'inline code with other characters',
    node: { type: 'inlineCode', value: 'see example-org/sample#12' },
  },
  {
    name: 'inline code with a missing task',
    node: { type: 'inlineCode', value: 'tq-999' },
  },
])('leaves $name as it is', ({ node }) => {
  expect(transform(node)).toEqual([node])
})

it.each(['tq-12', firstId, 'proposal-4', `${firstId}/todo-2`])(
  'replaces inline code of %s with the reference',
  (value) => {
    expect(
      transform({ type: 'inlineCode', value }, { writerId: firstId }),
    ).toEqual([
      linkNode(`https://watch-reference.invalid/${value}`, textNode(value)),
    ])
  },
)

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

const origin = 'https://watch.example.test'
const taskUrl = 'https://tq.fohte.net/tasks/12'
const sessionUrl = `${origin}/?session=${firstId}&screen=conversation`
const cardUrl = `?session=${firstId}&message=proposal-4`
const todoUrl = `?session=${firstId}&message=todo-2`
const shortId = firstId.slice(0, 8)

const referenceNode = (text: string) =>
  linkNode(`https://watch-reference.invalid/${text}`, textNode(text))

beforeEach(() => {
  vi.stubGlobal('window', { location: { href: sessionUrl } })
})
afterEach(() => {
  vi.unstubAllGlobals()
})

it.each([
  ...[
    taskUrl,
    '12',
    '#12',
    'tq-12',
    'タスク #12',
    'task 12 (tq)',
    `tq の tq-12 (${taskUrl})`,
  ].map((label) => ({ url: taskUrl, label, reference: 'tq-12' })),
  ...[
    sessionUrl,
    firstId,
    shortId,
    `session ${shortId}`,
    `セッション（${firstId}）`,
  ].map((label) => ({ url: sessionUrl, label, reference: firstId })),
  ...[
    cardUrl,
    'proposal-4',
    '#4',
    'proposal #4',
    `セッション ${shortId} の proposal-4`,
    `${firstId}/proposal-4`,
  ].map((label) => ({
    url: cardUrl,
    label,
    reference: `${firstId}/proposal-4`,
  })),
  ...['todo 2', 'to-do 2'].map((label) => ({
    url: todoUrl,
    label,
    reference: `${firstId}/todo-2`,
  })),
])(
  'replaces a link to $url labeled $label with the reference',
  ({ url, label, reference }) => {
    expect(transform(linkNode(url, textNode(label)))).toEqual([
      referenceNode(reference),
    ])
  },
)

it.each([
  { url: taskUrl, label: 'tq-123', reference: 'tq-12' },
  { url: sessionUrl, label: 'the review', reference: firstId },
  { url: cardUrl, label: 'todo-4', reference: `${firstId}/proposal-4` },
  { url: cardUrl, label: 'to-do 4', reference: `${firstId}/proposal-4` },
  { url: todoUrl, label: 'proposal 2', reference: `${firstId}/todo-2` },
])(
  'keeps the label $label before the reference of $url',
  ({ url, label, reference }) => {
    expect(transform(linkNode(url, textNode(label)))).toEqual([
      textNode(label),
      textNode(' '),
      referenceNode(reference),
    ])
  },
)

it.each([
  '',
  `${taskUrl}/pages/1`,
  `${taskUrl}#comment-1`,
  `${taskUrl}?tab=pages`,
  'https://tq.fohte.net/tasks/999',
  `${origin}/?session=${unknownId}`,
  `${origin}/?session=${firstId}&message=msg-1`,
  `${origin}/?session=${firstId}&screen=item`,
  `${origin}/?session=${firstId}&newSession=form`,
  `${origin}/?session=${firstId}#top`,
  `${origin}/docs?session=${firstId}`,
  `https://other.example.test/?session=${firstId}`,
  `?session=${firstId}&message=todo-9`,
])('leaves a link to %s as it is', (url) => {
  const node = linkNode(url, textNode('12'))

  expect(transform(node)).toEqual([node])
})

it.each([
  {
    name: 'a proposal of the writer',
    url: cardUrl,
    writerId: firstId,
    reference: 'proposal-4',
  },
  {
    name: 'a to-do of the writer',
    url: todoUrl,
    writerId: firstId,
    reference: 'todo-2',
  },
  {
    name: 'a card of another session',
    url: cardUrl,
    writerId: secondId,
    reference: `${firstId}/proposal-4`,
  },
])(
  'replaces a URL to $name with $reference',
  ({ url, writerId, reference }) => {
    expect(transform(linkNode(url, textNode(url)), { writerId })).toEqual([
      referenceNode(reference),
    ])
  },
)

it.each([
  { name: 'number', url: taskUrl },
  { name: 'UUID', url: taskIdUrl },
])(
  'changes only the URL of a link to a task $name in a document',
  ({ url }) => {
    expect(
      transform(linkNode(url, textNode('#12')), { asWritten: true }),
    ).toEqual([
      linkNode('https://watch-reference.invalid/tq-12', textNode('#12')),
    ])
  },
)

it('marks a task linked after it was written bare as repeated', () => {
  const tree = {
    type: 'root',
    children: [textNode('tq-12 '), linkNode(taskUrl, textNode(taskUrl))],
  }

  remarkLinkReferences(itemScope)(tree)

  expect(tree).toEqual({
    type: 'root',
    children: [
      referenceNode('tq-12'),
      textNode(' '),
      linkNode('https://watch-reference.invalid/!tq-12', textNode('tq-12')),
    ],
  })
})

it('finds the tasks that only URLs name', () => {
  expect(findTaskNumbers(`${taskUrl} ${taskUrl}/pages/1`)).toEqual(['12'])
})

it.each([
  { url: taskIdUrl, label: taskIdUrl },
  { url: taskIdUrl.toUpperCase(), label: 'task #12' },
  { url: taskIdUrl, label: 'tq-12 のタスク (12)' },
])(
  'replaces a link to a task UUID labeled $label with the reference',
  ({ url, label }) => {
    expect(transform(linkNode(url, textNode(label)))).toEqual([
      referenceNode('tq-12'),
    ])
  },
)

it('keeps a label that says more before the reference of a task UUID', () => {
  expect(transform(linkNode(taskIdUrl, textNode('the plan')))).toEqual([
    textNode('the plan'),
    textNode(' '),
    referenceNode('tq-12'),
  ])
})

it.each([
  `${taskIdUrl}/pages/1`,
  `${taskIdUrl}#comment-1`,
  `${taskIdUrl}?tab=pages`,
  `https://tq.fohte.net/tasks/${missingTaskId}`,
  'https://tq.fohte.net/tasks/0198c0de-0000-7000-8000-00000000000c',
])('leaves a link to %s as it is', (url) => {
  const node = linkNode(url, textNode('12'))

  expect(transform(node)).toEqual([node])
})

it('marks a task written by number and then by UUID as repeated', () => {
  const tree = {
    type: 'root',
    children: [textNode('tq-12 '), linkNode(taskIdUrl, textNode(taskIdUrl))],
  }

  remarkLinkReferences({
    ...itemScope,
    tasksById: new Map([[taskId, { number: 12 }]]),
  })(tree)

  expect(tree).toEqual({
    type: 'root',
    children: [
      referenceNode('tq-12'),
      textNode(' '),
      linkNode('https://watch-reference.invalid/!tq-12', textNode('tq-12')),
    ],
  })
})

it('finds the task UUIDs that tq accepts in URLs, lowercased', () => {
  expect(
    findTaskUrlIds(
      [
        taskIdUrl.toUpperCase(),
        `${taskIdUrl}/pages/1`,
        'https://tq.fohte.net/tasks/0198c0de-0000-0000-8000-00000000000a',
        'https://tq.fohte.net/tasks/12',
      ].join(' '),
    ),
  ).toEqual([taskId])
})

it('finds the cards that only URLs name', () => {
  expect(findCardKeys(`[a](${cardUrl}).`, null)).toEqual([
    `${firstId}/proposal-4`,
  ])
})
