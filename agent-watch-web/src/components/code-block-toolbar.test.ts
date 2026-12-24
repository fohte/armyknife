import { expect, it } from 'vitest'

import { formatRunningTime } from '#components/code-block-toolbar'

it.each([
  { name: 'under a minute', seconds: 5, text: '0:05' },
  { name: 'the last second under an hour', seconds: 3599, text: '59:59' },
  { name: 'one hour', seconds: 3600, text: '1:00:00' },
  { name: 'over an hour', seconds: 3734, text: '1:02:14' },
])('shows $name as $text', ({ seconds, text }) => {
  expect(formatRunningTime(seconds)).toEqual(text)
})
