import { expect, it } from 'vitest'

import { toSessionLinkTarget } from '#session-link-targets'
import type { Session } from '#types'

const session: Session = {
  id: 'sample-session',
  category: 'needs_action',
  isEnded: false,
  isPaused: false,
  kind: null,
  title: 'Sample session',
  preview: null,
  elapsedSeconds: 0,
  unread: false,
  task: null,
  repo: 'sample-org/sample-repo',
  project: 'sample-repo',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}

it('reuses a link target for the same session object', () => {
  const updatedSession: Session = { ...session, title: 'Updated session' }
  const first = toSessionLinkTarget(session)
  const repeated = toSessionLinkTarget(session)
  const next = toSessionLinkTarget(updatedSession)

  const getActual = () => ({
    first,
    sameSessionReference: repeated === first,
    next,
    updatedSessionReference: next !== first,
  })

  expect(getActual()).toEqual({
    first: {
      id: 'sample-session',
      task: null,
      repo: 'sample-org/sample-repo',
      title: 'Sample session',
      category: 'needs_action',
      kind: null,
      preview: null,
      isEnded: false,
    },
    sameSessionReference: true,
    next: {
      id: 'sample-session',
      task: null,
      repo: 'sample-org/sample-repo',
      title: 'Updated session',
      category: 'needs_action',
      kind: null,
      preview: null,
      isEnded: false,
    },
    updatedSessionReference: true,
  })
})
