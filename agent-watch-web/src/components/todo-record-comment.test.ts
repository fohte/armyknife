import { expect, it } from 'vitest'

import { splitCommentImages } from '#components/todo-record-comment'

const first = '![first.png](/api/images/sample~image~first.png)'
const second = '![a \\[draft\\].png](/api/images/sample~image~second.png)'

it.each([
  {
    name: 'two images at the end',
    comment: `Looks right.\n\n${first}\n${second}`,
    expected: { text: 'Looks right.', images: `${first}\n${second}` },
  },
  {
    name: 'an image between lines of text',
    comment: `Before.\n${first}\nAfter.`,
    expected: { text: `Before.\n${first}\nAfter.`, images: '' },
  },
  {
    name: 'an image on a line with text',
    comment: `See ${first}`,
    expected: { text: `See ${first}`, images: '' },
  },
  {
    name: 'images alone',
    comment: first,
    expected: { text: '', images: first },
  },
  { name: 'no comment', comment: '', expected: { text: '', images: '' } },
])('splits off $name', ({ comment, expected }) => {
  expect(splitCommentImages(comment)).toEqual(expected)
})
