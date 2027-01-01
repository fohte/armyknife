import { expect, it } from 'vitest'

import {
  searchStartFrom,
  type StartFromBranch,
  type StartFromPullRequest,
} from '#new-session-start-from-model'

const pullRequest: StartFromPullRequest = {
  number: 23,
  title: 'Review the sample payload',
  url: 'https://github.com/example/repository/pull/23',
  branch: 'feature/sample-payload',
  isDraft: false,
  updatedAt: '2026-05-06T11:30:00Z',
}
const branch: StartFromBranch = {
  name: 'maintenance/oven-timer',
  lastCommittedAt: '2026-05-05T10:00:00Z',
  hasWorktree: false,
  sessionIds: [],
}

function search(
  query: string,
  pullRequests: readonly StartFromPullRequest[],
  branches: readonly StartFromBranch[],
) {
  const found = searchStartFrom(query, pullRequests, branches)
  return {
    pullRequests: found.pullRequests.map(({ number }) => number),
    branches: found.branches.map(({ name }) => name),
  }
}

it.each([
  { name: 'title matches without case', query: 'SAMPLE PAYLOAD' },
  { name: 'title words are in reverse order', query: 'payload sample' },
  {
    name: 'words are split between title and branch',
    query: 'review feature',
  },
  { name: 'number matches without a hash', query: '23' },
  { name: 'number matches with a hash', query: '#23' },
  { name: 'branch name matches', query: 'feature/sample' },
])('finds a pull request when $name', ({ query }) => {
  expect(search(query, [pullRequest], [branch])).toEqual({
    pullRequests: [23],
    branches: [],
  })
})

it.each([
  { name: 'case differs', query: 'OVEN-TIMER' },
  { name: 'the separator is omitted', query: 'oventimer' },
])('finds a branch when $name', ({ query }) => {
  expect(search(query, [pullRequest], [branch])).toEqual({
    pullRequests: [],
    branches: ['maintenance/oven-timer'],
  })
})

it.each([{ query: '12' }, { query: '#12' }])(
  'ranks the pull request numbered exactly $query first',
  ({ query }) => {
    const pullRequests = [
      { ...pullRequest, number: 120 },
      { ...pullRequest, number: 12 },
    ]
    expect(search(query, pullRequests, [])).toEqual({
      pullRequests: [12, 120],
      branches: [],
    })
  },
)

it('ranks a title match above a branch match', () => {
  const pullRequests = [
    { ...pullRequest, number: 1, title: 'Tune', branch: 'fix/kettle' },
    { ...pullRequest, number: 2, title: 'Kettle', branch: 'fix/tune' },
  ]
  expect(search('kettle', pullRequests, [])).toEqual({
    pullRequests: [2, 1],
    branches: [],
  })
})

it('keeps the received order of equally good matches', () => {
  const branches = [
    { ...branch, name: 'kettle-whistle-pitch' },
    { ...branch, name: 'kettle-lid' },
  ]
  expect(search('kettle', [], branches)).toEqual({
    pullRequests: [],
    branches: ['kettle-whistle-pitch', 'kettle-lid'],
  })
})

it.each([
  {
    name: 'forgives a typo when nothing matches exactly',
    branches: ['fix/kettle'],
    expected: ['fix/kettle'],
  },
  {
    name: 'ignores typos when something matches exactly',
    branches: ['fix/kettle', 'fix/ketle'],
    expected: ['fix/ketle'],
  },
])('$name', ({ branches, expected }) => {
  const found = search(
    'ketle',
    [],
    branches.map((name) => ({ ...branch, name })),
  )
  expect(found).toEqual({ pullRequests: [], branches: expected })
})

it.each([
  {
    name: 'the same pull request',
    query: 'https://github.com/example/repository/pull/23/files',
    pullRequests: [23],
  },
  {
    name: 'a different repository',
    query: 'https://github.com/example/another-repository/pull/23/files',
    pullRequests: [],
  },
  {
    name: 'a different pull request',
    query: 'https://github.com/example/repository/pull/24/files',
    pullRequests: [],
  },
])('narrows to a URL for $name', ({ query, pullRequests }) => {
  expect(search(query, [pullRequest], [branch])).toEqual({
    pullRequests,
    branches: [],
  })
})
