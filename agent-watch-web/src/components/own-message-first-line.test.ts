import { describe, expect, it } from 'vitest'

import { ownMessageFirstLine } from '#components/own-message-first-line'

const image = {
  type: 'image' as const,
  source: '/sample.png',
  available: true,
}
const file = { type: 'file' as const, name: 'sample.txt' }

describe('ownMessageFirstLine', () => {
  it.each([
    {
      name: 'a text message',
      message: { type: 'user' as const, text: '\n  \nFirst line\nSecond line' },
      expected: 'First line',
    },
    {
      name: 'a reply to a quote',
      message: {
        type: 'user' as const,
        text: '> Quoted line\n\n  > Another\nDo it this way',
      },
      expected: 'Do it this way',
    },
    {
      name: 'only a quote',
      message: { type: 'user' as const, text: '\n> Quoted line' },
      expected: '> Quoted line',
    },
    {
      name: 'text after an image',
      message: {
        type: 'user_with_content' as const,
        content: [image, { type: 'text' as const, text: 'Look at this' }],
      },
      expected: 'Look at this',
    },
    {
      name: 'only an image',
      message: { type: 'user_with_content' as const, content: [image] },
      expected: 'Image',
    },
    {
      name: 'only a file',
      message: { type: 'queued_user' as const, content: [file] },
      expected: 'File',
    },
  ])('reads $name', ({ message, expected }) => {
    expect(ownMessageFirstLine(message)).toBe(expected)
  })
})
