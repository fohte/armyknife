import { renderToStaticMarkup } from 'react-dom/server'
import { expect, it } from 'vitest'

import { DirectorySearch } from '#components/directory-search'
import { createNewSessionStoryState } from '#new-session-story-fixtures.test'

it('shows only the name, path and last used time in the highlighted row on desktop', () => {
  const markup = renderToStaticMarkup(
    <DirectorySearch
      now={new Date('2026-05-06T12:00:00Z')}
      onSelect={() => undefined}
      state={createNewSessionStoryState()}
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
