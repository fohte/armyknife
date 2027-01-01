import { expect, it } from 'vitest'

import {
  decodeNewSessionDraft,
  emptyNewSessionDraftFields,
  encodeNewSessionDraft,
  type NewSessionDraft,
} from '#new-session-draft'

const validDraft: NewSessionDraft = {
  version: 2,
  savedAt: '2026-05-06T12:03:00.000Z',
  directory: { path: '/example/project', source: 'recent' },
  directoryQuery: 'project',
  engine: 'codex',
  selections: {
    claude: { model: null, effort: null },
    codex: { model: 'fixture-model-orbit', effort: 'high' },
  },
  startFrom: {
    kind: 'pull-request',
    number: 23,
    title: 'Add an example guard',
    branch: 'feature/example-guard',
    isDraft: false,
  },
  vibe: true,
  initialMessage: 'Continue the setup.',
}

it.each([
  {
    name: 'valid data',
    raw: JSON.stringify(validDraft),
    expected: validDraft,
  },
  {
    name: 'a directory with a display path',
    raw: JSON.stringify({
      ...validDraft,
      directory: { ...validDraft.directory, displayPath: '~/project' },
    }),
    expected: {
      ...validDraft,
      directory: { ...validDraft.directory, displayPath: '~/project' },
    },
  },
  {
    name: 'a non-string display path',
    raw: JSON.stringify({
      ...validDraft,
      directory: { ...validDraft.directory, displayPath: 1 },
    }),
    expected: null,
  },
  {
    name: 'a draft saved without vibe as off',
    raw: JSON.stringify({ ...validDraft, vibe: undefined }),
    expected: { ...validDraft, vibe: false },
  },
  { name: 'broken JSON', raw: '{broken', expected: null },
  {
    name: 'another version',
    raw: JSON.stringify({ ...validDraft, version: 3 }),
    expected: null,
  },
  {
    name: 'unknown engine',
    raw: JSON.stringify({ ...validDraft, engine: 'unknown' }),
    expected: null,
  },
  {
    name: 'invalid savedAt',
    raw: JSON.stringify({ ...validDraft, savedAt: 'not-a-date' }),
    expected: null,
  },
])('decodes $name', ({ raw, expected }) => {
  expect(decodeNewSessionDraft(raw)).toEqual(expected)
})

it.each([
  {
    name: 'a branch choice without a branch name',
    startFrom: { kind: 'branch' },
  },
  {
    name: 'a pull request choice with a string number',
    startFrom: {
      kind: 'pull-request',
      number: '23',
      title: 'Add an example guard',
      branch: 'feature/example-guard',
      isDraft: false,
    },
  },
  {
    name: 'a pull request choice with a fractional number',
    startFrom: {
      kind: 'pull-request',
      number: 23.5,
      title: 'Add an example guard',
      branch: 'feature/example-guard',
      isDraft: false,
    },
  },
])('rejects $name in a version 2 draft', ({ startFrom }) => {
  expect(
    decodeNewSessionDraft(JSON.stringify({ ...validDraft, startFrom })),
  ).toEqual(null)
})

it.each([
  {
    name: 'old main worktree choice',
    worktree: true,
    startFrom: { kind: 'new-worktree' },
  },
  {
    name: 'old no-worktree choice',
    worktree: false,
    startFrom: { kind: 'no-worktree' },
  },
])(
  'restores $name without losing the other fields',
  ({ worktree, startFrom }) => {
    const legacy = {
      version: 1,
      savedAt: validDraft.savedAt,
      directory: validDraft.directory,
      directoryQuery: validDraft.directoryQuery,
      engine: validDraft.engine,
      selections: validDraft.selections,
      worktree,
      initialMessage: validDraft.initialMessage,
    }
    expect(decodeNewSessionDraft(JSON.stringify(legacy))).toEqual({
      version: 2,
      savedAt: validDraft.savedAt,
      directory: validDraft.directory,
      directoryQuery: validDraft.directoryQuery,
      engine: validDraft.engine,
      selections: validDraft.selections,
      startFrom,
      vibe: false,
      initialMessage: validDraft.initialMessage,
    })
  },
)

it('encodes the default values as an empty draft', () => {
  expect(
    encodeNewSessionDraft(emptyNewSessionDraftFields(), '2026-05-06T12:03:00Z'),
  ).toEqual('')
})
