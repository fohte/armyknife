import { renderToStaticMarkup } from 'react-dom/server'
import { expect, it } from 'vitest'

import { SessionDirectoryList } from '#components/session-directory-list'

it('shows the display path of a candidate, or its path when it has none', () => {
  const markup = renderToStaticMarkup(
    <SessionDirectoryList
      activeIndex={0}
      directories={[
        {
          path: '/Users/example/work/service',
          displayPath: '~/work/service',
          source: 'recent',
        },
        { path: '/srv/handbook', source: 'repo' },
      ]}
      idPrefix="directory"
      isLoading={false}
      onActiveIndexChange={() => undefined}
      onSelect={() => undefined}
    />,
  )

  expect(
    Array.from(
      markup.matchAll(/session-directory-option-path">([^<]*)</g),
      (match) => match[1],
    ),
  ).toEqual(['~/work/service', '/srv/handbook'])
})

it('names each candidate by the last two levels of its path', () => {
  const markup = renderToStaticMarkup(
    <SessionDirectoryList
      activeIndex={0}
      directories={[
        { path: '/Users/example/work/service', source: 'recent' },
        { path: '/Users/example/oss/service/', source: 'repo' },
        { path: '/srv', source: 'path' },
        { path: '/', source: 'path' },
      ]}
      idPrefix="directory"
      isLoading={false}
      onActiveIndexChange={() => undefined}
      onSelect={() => undefined}
    />,
  )

  expect(
    Array.from(
      markup.matchAll(/session-directory-option-title">([^<]*)</g),
      (match) => match[1],
    ),
  ).toEqual(['work/service', 'oss/service', 'srv', '/'])
})

it('shows only the name, path and last used time in the highlighted row', () => {
  const markup = renderToStaticMarkup(
    <SessionDirectoryList
      activeIndex={0}
      directories={[
        {
          path: '/Users/example/work/service',
          displayPath: '~/work/service',
          source: 'recent',
          lastUsedAt: '2026-05-06T10:00:00Z',
        },
      ]}
      idPrefix="directory"
      isLoading={false}
      now={new Date('2026-05-06T12:00:00Z')}
      onActiveIndexChange={() => undefined}
      onSelect={() => undefined}
    />,
  )

  expect(/aria-selected="true"[^>]*>(.*?)<\/button>/.exec(markup)?.[1]).toBe(
    '<span class="session-directory-option-label">' +
      '<span class="session-directory-option-title">work/service</span> ' +
      '<span class="session-directory-option-path">~/work/service</span>' +
      '</span>' +
      '<span class="session-directory-option-when">2h ago</span>',
  )
})
