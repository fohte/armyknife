import { renderToStaticMarkup } from 'react-dom/server'
import { expect, it } from 'vitest'

import { SessionDirectoryList } from '#components/session-directory-list'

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
