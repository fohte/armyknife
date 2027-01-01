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

function paths(query: string) {
  return searchDirectories(candidates, [], query).map(({ path }) =>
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
      name: 'a match inside a name goes above a whole owner',
      query: 'kitchen',
      list: [repo('kitchen/apron'), repo('example/minikitchen')],
      expected: [repo('example/minikitchen'), repo('kitchen/apron')],
    },
    {
      name: 'a tie does not favor the shorter name',
      query: 'spo',
      list: [repo('a/spoon-holder'), repo('b/spoon')],
      expected: [repo('a/spoon-holder'), repo('b/spoon')],
    },
    {
      name: 'a recent one stays above a better match among the rest',
      query: 'kitchen',
      list: [
        repo('example/kitchen'),
        { ...repo('kitchen/teapot'), source: 'recent' as const },
      ],
      expected: [
        { ...repo('kitchen/teapot'), source: 'recent' },
        repo('example/kitchen'),
      ],
    },
  ])('$name', ({ query, list, expected }) => {
    expect(searchDirectories(list, [], query)).toEqual(expected)
  })

  it.each([
    { name: 'a directory outside the candidates', query: '~/notes' },
    { name: 'a path that a repository also matches', query: '/example' },
  ])('lists only the typed path: $name', ({ query }) => {
    const match: SessionDirectory = {
      path: '/home/sample/notes',
      source: 'path',
    }

    expect(searchDirectories(candidates, [match], query)).toEqual([match])
  })

  it('searches the repositories when the typed path does not exist', () => {
    expect(paths('/example/kitchen')).toEqual(['example/kitchen'])
  })

  it('does not cut the number of results', () => {
    const many = Array.from({ length: 200 }, (_, index) =>
      repo(`example/spoon-${String(index)}`),
    )

    expect(searchDirectories(many, [], 'spoon')).toEqual(many)
  })
})
