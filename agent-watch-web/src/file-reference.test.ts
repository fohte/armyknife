import { describe, expect, it } from 'vitest'

import {
  linesAround,
  parseFileLink,
  parseFileReference,
  splitFileLines,
} from '#file-reference'

describe('parseFileReference', () => {
  it.each([
    { text: 'src/retry.ts', expected: { path: 'src/retry.ts', lines: null } },
    { text: 'Makefile', expected: { path: 'Makefile', lines: null } },
    {
      text: 'src/retry.ts:12',
      expected: { path: 'src/retry.ts', lines: { start: 12, end: 12 } },
    },
    {
      text: 'src/retry.ts:12-20',
      expected: { path: 'src/retry.ts', lines: { start: 12, end: 20 } },
    },
    {
      text: '/repo/src/retry.ts:12',
      expected: {
        path: '/repo/src/retry.ts',
        lines: { start: 12, end: 12 },
      },
    },
  ])('reads $text as a file', ({ text, expected }) => {
    expect(parseFileReference(text)).toEqual({ text, ...expected })
  })

  it.each([
    { name: 'a command', text: 'mise run test' },
    { name: 'a URL without a scheme', text: '//example.com/retry.ts' },
    { name: 'a home path', text: '~/notes.md' },
    { name: 'a parent segment', text: 'src/../retry.ts' },
    { name: 'a URL', text: 'https://example.com' },
    { name: 'line zero', text: 'src/retry.ts:0' },
    { name: 'a backward range', text: 'src/retry.ts:20-12' },
    { name: 'a column', text: 'src/retry.ts:12:4' },
  ])('does not read $name as a file', ({ text }) => {
    expect(parseFileReference(text)).toEqual(null)
  })
})

describe('parseFileLink', () => {
  const lines = { start: 12, end: 20 }

  it.each([
    {
      link: 'src/retry.ts#L12',
      expected: {
        text: 'src/retry.ts:12',
        path: 'src/retry.ts',
        lines: { start: 12, end: 12 },
      },
    },
    {
      link: 'src/retry.ts#L12-L20',
      expected: { text: 'src/retry.ts:12-20', path: 'src/retry.ts', lines },
    },
    {
      link: 'my notes.md:12-20',
      expected: { text: 'my notes.md:12-20', path: 'my notes.md', lines },
    },
    { link: 'https://example.com/retry.ts', expected: null },
    { link: '?session=fixture-session', expected: null },
    { link: '#L12', expected: null },
    { link: '~/notes.md', expected: null },
    { link: '../retry.ts', expected: null },
    { link: 'docs/guide.md#usage', expected: null },
  ])('reads $link', ({ link, expected }) => {
    expect(parseFileLink(link)).toEqual(expected)
  })
})

it.each([
  { content: 'a\nb\n', expected: ['a', 'b'] },
  { content: 'a\r\nb', expected: ['a', 'b'] },
  { content: 'a\n\n', expected: ['a', ''] },
  { content: '', expected: [] },
])('splits $content into lines', ({ content, expected }) => {
  expect(splitFileLines(content)).toEqual(expected)
})

it.each([
  {
    name: 'the lines around the referenced ones',
    total: 40,
    lines: { start: 12, end: 14 },
    expected: { start: 9, end: 17 },
  },
  {
    name: 'no lines past either end of the file',
    total: 4,
    lines: { start: 2, end: 9 },
    expected: { start: 1, end: 4 },
  },
  {
    name: 'the first lines without a referenced line',
    total: 40,
    lines: null,
    expected: { start: 1, end: 7 },
  },
  {
    name: 'the last lines when the file ends before the referenced one',
    total: 40,
    lines: { start: 50, end: 52 },
    expected: { start: 34, end: 40 },
  },
])('shows $name', ({ total, lines, expected }) => {
  expect(linesAround(total, lines, 3)).toEqual(expected)
})
