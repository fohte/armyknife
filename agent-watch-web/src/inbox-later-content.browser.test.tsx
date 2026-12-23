import { act } from 'react'
import { createRoot } from 'react-dom/client'
import { expect, it, vi } from 'vitest'

import { InboxLaterContent } from '#inbox-later-content'
import { separateLaterSessions } from '#inbox-later-groups'
import type { PullRequestCondition, Session, UntilDoneTarget } from '#types'

function pullRequest(
  repository: string,
  condition?: PullRequestCondition,
): UntilDoneTarget {
  const url = `https://github.com/sample-org/${repository}/pull/731`
  return {
    id: url,
    kind: 'github_pull_request',
    reference: condition === 'approved' ? `approved:${url}` : url,
    title: 'Improve upload retry handling',
    url,
    state: 'waiting',
    ...(condition === undefined ? {} : { condition }),
  }
}

function waitingSession(id: string, targets: UntilDoneTarget[]): Session {
  return {
    id,
    workType: null,
    category: 'later',
    isPaused: false,
    kind: null,
    title: id,
    preview: null,
    elapsedSeconds: 8,
    unread: false,
    task: null,
    repo: 'sample-org/upload-service',
    project: 'upload-service',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
    untilDone: { waiting: true, targets },
  }
}

function renderGroups(targetsBySession: readonly UntilDoneTarget[][]) {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  const sessions = targetsBySession.map((targets, index) =>
    waitingSession(`sample-session-${String(index)}`, targets),
  )
  const container = document.createElement('div')
  const root = createRoot(container)
  act(() => {
    root.render(
      <InboxLaterContent
        sessions={sessions}
        selectedId={null}
        selectedGroupId={null}
        onSelect={() => undefined}
        isMobile={false}
        groupByProject={false}
        // Folded, so that only the headers render.
        collapsedGroupIds={
          new Set(separateLaterSessions(sessions).groups.map(({ id }) => id))
        }
        onToggleGroup={() => undefined}
      />,
    )
  })
  const groups = Array.from(
    container.querySelectorAll('.later-group'),
    (group) => ({
      reference: group.querySelector('.later-group-reference')?.textContent,
      state: group.querySelector('.later-group-state')?.textContent,
    }),
  )
  act(() => {
    root.unmount()
  })
  vi.unstubAllGlobals()
  return groups
}

it.each([
  {
    name: 'splits an approval wait from a merge wait on one pull request',
    targets: [
      [pullRequest('upload-service', 'approved')],
      [pullRequest('upload-service', 'merged')],
      [pullRequest('upload-service')],
    ],
    expected: [
      { reference: 'PR #731', state: 'Waiting for approval' },
      { reference: 'PR #731', state: 'Waiting' },
    ],
  },
  {
    name: 'lists a session that waits for both in both groups',
    targets: [
      [
        pullRequest('upload-service', 'approved'),
        pullRequest('upload-service', 'merged'),
      ],
    ],
    expected: [
      { reference: 'PR #731', state: 'Waiting for approval' },
      { reference: 'PR #731', state: 'Waiting' },
    ],
  },
  {
    name: 'names the repository of pull requests that share a number',
    targets: [
      [pullRequest('upload-service', 'approved')],
      [pullRequest('billing-service')],
    ],
    expected: [
      {
        reference: 'PR #731 (sample-org/upload-service)',
        state: 'Waiting for approval',
      },
      {
        reference: 'PR #731 (sample-org/billing-service)',
        state: 'Waiting',
      },
    ],
  },
])('$name', ({ targets, expected }) => {
  expect(renderGroups(targets)).toEqual(expected)
})
