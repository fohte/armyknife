import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import type { SessionUsage } from '#agent-usage'
import { UNTITLED_SESSION_TITLE } from '#components/session-heading'
import { SessionInfoSheetSummary } from '#components/session-info-sheet-summary'

let container: HTMLDivElement
let root: Root

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
})

afterEach(() => {
  act(() => {
    root.unmount()
  })
  container.remove()
  vi.unstubAllGlobals()
})

const session = {
  parent: { id: 'parent-session', title: 'Sample parent' },
  repo: 'example/service',
  branch: 'feature/sample',
  worktreePath: null,
}

const usage: SessionUsage = {
  sessionId: 'sample-session',
  engine: 'claude',
  model: 'Sample 1.0',
  effort: 'medium',
  context: { usedTokens: 84_300, windowTokens: 200_000, usedPercentage: 42 },
  rateLimits: { fiveHour: null, sevenDay: null },
  version: '2.4.0',
  observedAt: '2026-12-01T10:42:00.000Z',
}

const parentRow = 'ParentSample parent▸'
const repoRow = 'example/service⑂feature/sample'
const modelRow = 'claude Sample 1.0 (medium)'
const measureRow = '84.3k (42%) · v2.4.0'

it.each([
  {
    description: 'all items',
    props: { session, usage },
    expected: [parentRow, repoRow, modelRow, measureRow],
  },
  {
    description: 'no parent',
    props: { session: { ...session, parent: null }, usage },
    expected: [repoRow, modelRow, measureRow],
  },
  {
    description: 'an untitled parent',
    props: {
      session: { ...session, parent: { id: 'parent-session', title: null } },
      usage: null,
    },
    expected: [`Parent${UNTITLED_SESSION_TITLE}▸`, repoRow],
  },
  {
    description: 'no branch',
    props: { session: { ...session, branch: null }, usage },
    expected: [parentRow, 'example/service', modelRow, measureRow],
  },
  {
    description: 'no usage',
    props: { session, usage: null },
    expected: [parentRow, repoRow],
  },
  {
    description: 'an engine and a version only',
    props: {
      session,
      usage: { ...usage, model: null, effort: null, context: null },
    },
    expected: [parentRow, repoRow, 'claude', 'v2.4.0'],
  },
  {
    description: 'no version',
    props: { session, usage: { ...usage, version: null } },
    expected: [parentRow, repoRow, modelRow, '84.3k (42%)'],
  },
])('lists the rows with $description', ({ props, expected }) => {
  act(() => {
    root.render(
      <SessionInfoSheetSummary {...props} onSelectSession={() => undefined} />,
    )
  })

  // The repository name is rendered a second time to measure its width.
  for (const measure of container.querySelectorAll('.session-repo-measure')) {
    measure.remove()
  }
  const rows = Array.from(
    container.querySelectorAll('.session-info-sheet-summary > *'),
    (row) => row.textContent,
  )
  expect(rows).toEqual(expected)
})

const fittingRepo = 'example/notification-service'
const overflowingRepo =
  'example/long-running-notification-delivery-retry-scheduling-and-reconciliation-service'
const worktreePath = '/work/example/service'

it.each([
  {
    description: 'a repository name that fits',
    repo: fittingRepo,
    path: null,
    repoNameCut: false,
  },
  {
    description: 'a repository name that fits and a worktree path',
    repo: fittingRepo,
    path: worktreePath,
    repoNameCut: false,
  },
  {
    description: 'an overflowing repository name and a worktree path',
    repo: overflowingRepo,
    path: worktreePath,
    repoNameCut: true,
  },
])(
  'cuts a long branch name before $description',
  ({ repo, path, repoNameCut }) => {
    container.style.width = '390px'
    act(() => {
      root.render(
        <SessionInfoSheetSummary
          session={{
            ...session,
            repo,
            branch: 'feature/rebuild-delivery-retry-scheduling-across-regions',
            worktreePath: path,
          }}
          usage={null}
          onSelectSession={() => undefined}
        />,
      )
    })
    const element = (selector: string) => {
      const found = container.querySelector<HTMLElement>(selector)
      if (found === null) throw new Error(`Expected ${selector}`)
      return found
    }
    const line = element('.conversation-repo-line')
    const name = element('.session-repo-name')
    const branch = element('.session-branch')
    const branchItem =
      branch.closest('.conversation-worktree-path-trigger') ?? branch
    const bounds = branchItem.getBoundingClientRect()

    const snapshot = () => ({
      lineOverflow: window.getComputedStyle(line).overflow,
      repoNameCut: name.scrollWidth > name.clientWidth,
      branchShown: bounds.width > 0,
      branchFits: bounds.right <= line.getBoundingClientRect().right,
      branchCut: branch.scrollWidth > branch.clientWidth,
    })
    expect(snapshot()).toEqual({
      lineOverflow: 'visible',
      repoNameCut,
      branchShown: true,
      branchFits: true,
      branchCut: true,
    })
  },
)
