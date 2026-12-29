import { renderToStaticMarkup } from 'react-dom/server'
import { expect, it } from 'vitest'

import { WaitingDuration } from '#components/waiting-duration'
import type { Session } from '#types'

const session: Session = {
  id: 'sample-session',
  category: 'needs_action',
  isPaused: false,
  kind: 'Review',
  title: 'Rework the notification resend',
  preview: null,
  elapsedSeconds: 0,
  unread: false,
  task: null,
  repo: 'example/service',
  project: 'sample project',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}

it.each([
  {
    name: 'zero seconds',
    elapsedSeconds: 0,
    expectedMarkup: '<div class="pending-card-waiting">Waiting for 1m</div>',
  },
  {
    name: 'less than a minute',
    elapsedSeconds: 59,
    expectedMarkup: '<div class="pending-card-waiting">Waiting for 1m</div>',
  },
  {
    name: 'one minute',
    elapsedSeconds: 60,
    expectedMarkup: '<div class="pending-card-waiting">Waiting for 1m</div>',
  },
  {
    name: 'one hour',
    elapsedSeconds: 3_600,
    expectedMarkup: '<div class="pending-card-waiting">Waiting for 1h</div>',
  },
  {
    name: 'one day',
    elapsedSeconds: 86_400,
    expectedMarkup: '<div class="pending-card-waiting">Waiting for 1d</div>',
  },
  {
    name: 'two days',
    elapsedSeconds: 172_800,
    expectedMarkup: '<div class="pending-card-waiting">Waiting for 2d</div>',
  },
])(
  'shows the $name wait in the largest unit',
  ({ elapsedSeconds, expectedMarkup }) => {
    expect(
      renderToStaticMarkup(
        <WaitingDuration session={{ ...session, elapsedSeconds }} />,
      ),
    ).toEqual(expectedMarkup)
  },
)
