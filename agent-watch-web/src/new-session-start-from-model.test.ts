import { expect, it } from 'vitest'

import {
  matchesStartFromBranch,
  matchesStartFromPullRequest,
  pullRequestNumberFromUrl,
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
  name: 'maintenance/sample-cleanup',
  lastCommittedAt: '2026-05-05T10:00:00Z',
  hasWorktree: false,
  sessionIds: [],
}

it.each([
  { name: 'title matches without case', query: 'SAMPLE PAYLOAD' },
  { name: 'number matches without a hash', query: '23' },
  { name: 'number matches with a hash', query: '#23' },
  { name: 'branch name matches', query: 'feature/sample' },
])('matches a pull request by $name', ({ query }) => {
  expect(matchesStartFromPullRequest(query, pullRequest)).toEqual(true)
})

it('extracts the number from a pull request URL with a trailing page path', () => {
  const query = 'https://github.com/example/repository/pull/23/files'
  expect(pullRequestNumberFromUrl(query)).toEqual(23)
})

it('matches a pull request URL by its number', () => {
  const query = 'https://github.com/example/repository/pull/23/files'
  expect(matchesStartFromPullRequest(query, pullRequest)).toEqual(true)
})

it.each([
  {
    name: 'a different repository',
    query: 'https://github.com/example/another-repository/pull/23/files',
  },
  {
    name: 'a different pull request',
    query: 'https://github.com/example/repository/pull/24/files',
  },
])('does not match a URL for $name', ({ query }) => {
  expect(matchesStartFromPullRequest(query, pullRequest)).toEqual(false)
})

it('does not match a branch when the query is a pull request URL', () => {
  const query = 'https://github.com/example/repository/pull/23/files'
  expect(matchesStartFromBranch(query, branch)).toEqual(false)
})

it('matches a branch name without case', () => {
  expect(matchesStartFromBranch('SAMPLE-CLEANUP', branch)).toEqual(true)
})
