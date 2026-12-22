import { expect, it } from 'vitest'

import {
  referenceFromUrl,
  splitReferences,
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
