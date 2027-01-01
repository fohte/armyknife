import { describe, expect, it } from 'vitest'

import { searchDirectories } from '#directory-search'
import type { SessionDirectory } from '#new-session-api'

const root = '/home/sample/ghq/github.com'

function repo(name: string): SessionDirectory {
  return { path: `${root}/${name}`, source: 'repo' }
}

const recent: SessionDirectory = {
  path: `${root}/example/teapot`,
  source: 'recent',
}
const candidates = [
  recent,
  repo('kitchen/apron'),
  repo('example/kitchen'),
  repo('example/oven_timer'),
]

function paths(query: string, pathMatches: SessionDirectory[] = []) {
  return searchDirectories(candidates, pathMatches, query).map(({ path }) =>
    path.replace(`${root}/`, ''),
  )
}

describe('searchDirectories', () => {
  it.each([
    {
      name: 'an empty input lists only the recent ones',
      query: '',
      expected: ['example/teapot'],
    },
    {
      name: 'words in reverse order',
      query: 'kitchen example',
      expected: ['example/kitchen'],
    },
    {
      name: 'owner and name with a slash',
      query: 'example/kitchen',
      expected: ['example/kitchen'],
    },
    {
      name: 'another separator',
      query: 'oven-timer',
      expected: ['example/oven_timer'],
    },
    {
      name: 'no separator',
      query: 'oventimer',
      expected: ['example/oven_timer'],
    },
    {
      name: 'one mistyped letter',
      query: 'ovan',
      expected: ['example/oven_timer'],
    },
    {
      name: 'a repository name goes above an owner',
      query: 'kitchen',
      expected: ['example/kitchen', 'kitchen/apron'],
    },
    {
      name: 'recent ones stay first, then ties keep their order',
      query: 'example',
      expected: ['example/teapot', 'example/kitchen', 'example/oven_timer'],
    },
  ])('$name', ({ query, expected }) => {
    expect(paths(query)).toEqual(expected)
  })

  it.each([
    {
      name: 'adds the directory at a typed path',
      query: '~/notes',
      match: '/home/sample/notes',
      expected: ['/home/sample/notes'],
    },
    {
      name: 'lists a typed path once when it is already a result',
      query: '/example/kitchen',
      match: `${root}/example/kitchen`,
      expected: ['example/kitchen'],
    },
  ])('$name', ({ query, match, expected }) => {
    expect(paths(query, [{ path: match, source: 'path' }])).toEqual(expected)
  })

  it('does not cut the number of results', () => {
    const many = Array.from({ length: 200 }, (_, index) =>
      repo(`example/spoon-${String(index)}`),
    )

    expect(searchDirectories(many, [], 'spoon')).toEqual(many)
  })
})
