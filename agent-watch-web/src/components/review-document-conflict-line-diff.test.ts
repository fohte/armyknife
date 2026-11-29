import { expect, it } from 'vitest'

import { diffReviewDocumentLines } from '#components/review-document-conflict-line-diff'

it.each([
  {
    name: 'falls back to removing and adding every line over the work limit',
    before: Array.from(
      { length: 501 },
      (_, index) => `before-${String(index)}`,
    ).join('\n'),
    after: Array.from(
      { length: 501 },
      (_, index) => `after-${String(index)}`,
    ).join('\n'),
    expected: [
      ...Array.from({ length: 501 }, (_, index) => ({
        kind: 'removed' as const,
        text: `before-${String(index)}`,
      })),
      ...Array.from({ length: 501 }, (_, index) => ({
        kind: 'added' as const,
        text: `after-${String(index)}`,
      })),
    ],
  },
  {
    name: 'preserves the final empty line from trailing newlines',
    before: 'opening\n',
    after: 'opening\nadded\n',
    expected: [
      { kind: 'context', text: 'opening' },
      { kind: 'added', text: 'added' },
      { kind: 'context', text: '' },
    ],
  },
  {
    name: 'matches duplicate lines around a replacement',
    before: 'repeat\nkeep\nrepeat',
    after: 'repeat\nreplace\nrepeat',
    expected: [
      { kind: 'context', text: 'repeat' },
      { kind: 'removed', text: 'keep' },
      { kind: 'added', text: 'replace' },
      { kind: 'context', text: 'repeat' },
    ],
  },
  {
    name: 'adds a line when the previous value is empty',
    before: '',
    after: 'added',
    expected: [{ kind: 'added', text: 'added' }],
  },
  {
    name: 'returns no lines for two empty values',
    before: '',
    after: '',
    expected: [],
  },
  {
    name: 'returns context for an identical value',
    before: 'same',
    after: 'same',
    expected: [{ kind: 'context', text: 'same' }],
  },
])('$name', ({ before, after, expected }) => {
  expect(diffReviewDocumentLines(before, after)).toEqual(expected)
})
