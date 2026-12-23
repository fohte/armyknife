import { expect, it } from 'vitest'

import { isLinkTarget, parseCardMessageId } from '#card-references'
import type { ChatItem } from '#types'

it.each([
  { id: 'proposal-4', expected: { type: 'proposal', seq: 4 } },
  { id: 'todo-12', expected: { type: 'todo', seq: 12 } },
  { id: 'todo-012', expected: null },
  { id: 'session-1/todo-2', expected: null },
  { id: '123e4567-e89b-12d3-a456-426614174000', expected: null },
])('reads the card that the message ID $id names', ({ id, expected }) => {
  expect(parseCardMessageId(id)).toEqual(expected)
})

const proposal: ChatItem = {
  type: 'proposal',
  seq: 4,
  title: 'Pick a sample option',
  summary: null,
  options: [],
  answer: null,
  resolved: false,
  resolution: null,
  comment: null,
}

const todo: ChatItem = {
  type: 'todo',
  seq: 4,
  title: 'Check the sample page',
  detail: null,
  completed: false,
  resolution: null,
  comment: null,
}

it.each<{ name: string; message: ChatItem; id: string; expected: boolean }>([
  {
    name: 'a waiting proposal',
    message: proposal,
    id: 'proposal-4',
    expected: false,
  },
  {
    name: 'a proposal answered elsewhere',
    message: { ...proposal, resolved: true },
    id: 'proposal-4',
    expected: true,
  },
  {
    name: 'a withdrawn proposal',
    message: { ...proposal, resolution: 'withdrawn' },
    id: 'proposal-4',
    expected: true,
  },
  { name: 'a waiting to-do', message: todo, id: 'todo-4', expected: false },
  {
    name: 'a finished to-do',
    message: { ...todo, completed: true, resolution: 'completed' },
    id: 'todo-4',
    expected: true,
  },
  {
    name: 'a finished to-do under the name of a proposal',
    message: { ...todo, completed: true, resolution: 'completed' },
    id: 'proposal-4',
    expected: false,
  },
])('tells whether a link scrolls to $name', ({ message, id, expected }) => {
  expect(isLinkTarget(message, id)).toEqual(expected)
})
