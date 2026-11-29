import { act, type ComponentProps, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { type WaitCandidate, WaitPalette } from '#components/wait-palette'

const task: WaitCandidate = {
  id: 'task-guide',
  kind: 'task',
  number: 417,
  title: 'Draft the contributor guide',
}
const pullRequest: WaitCandidate = {
  id: 'pull-request-guide',
  kind: 'pull-request',
  number: 526,
  title: 'Add contribution examples',
}
const issue: WaitCandidate = {
  id: 'issue-navigation',
  kind: 'issue',
  number: 638,
  title: 'Improve keyboard navigation',
}
const session: WaitCandidate = {
  id: 'session-review',
  kind: 'session',
  title: 'Review the guide draft',
}

let container: HTMLDivElement
let root: Root | null = null

function renderPalette(
  props: Partial<ComponentProps<typeof WaitPalette>> = {},
) {
  root = createRoot(container)
  act(() => {
    root?.render(
      <WaitPalette
        sessionTitle="Prepare the contribution announcement"
        sessionTask={task}
        candidates={[pullRequest, issue]}
        relatedCandidates={[task, session]}
        recentCandidates={[]}
        {...props}
      />,
    )
  })
}

function getVisibleCandidates() {
  return Array.from(container.querySelectorAll('.wait-palette-row')).map(
    (row) => ({
      kind: row.querySelector('.wait-palette-row-kind')?.textContent ?? null,
      title:
        row.querySelector('.wait-palette-row-title strong')?.textContent ??
        null,
    }),
  )
}

function InteractivePalette({
  onToggleCandidate,
}: {
  onToggleCandidate: (candidate: WaitCandidate) => void
}) {
  const [activeCandidateId, setActiveCandidateId] = useState<string | null>(
    null,
  )
  return (
    <WaitPalette
      activeCandidateId={activeCandidateId}
      candidates={[pullRequest, issue]}
      onActiveCandidateChange={setActiveCandidateId}
      onToggleCandidate={onToggleCandidate}
      recentCandidates={[]}
      relatedCandidates={[task, session]}
      sessionTask={task}
      sessionTitle="Prepare the contribution announcement"
    />
  )
}

function pressKey(target: HTMLElement, key: string) {
  target.dispatchEvent(
    new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }),
  )
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.unstubAllGlobals()
})

it.each([
  {
    scope: 'all',
    expected: [
      { kind: 'tq #417', title: 'Draft the contributor guide' },
      { kind: 'Session', title: 'Review the guide draft' },
      { kind: 'PR #526', title: 'Add contribution examples' },
      { kind: 'Issue #638', title: 'Improve keyboard navigation' },
    ],
  },
  {
    scope: 'sessions',
    expected: [{ kind: 'Session', title: 'Review the guide draft' }],
  },
  {
    scope: 'tasks',
    expected: [{ kind: 'tq #417', title: 'Draft the contributor guide' }],
  },
  {
    scope: 'issues-and-pull-requests',
    expected: [
      { kind: 'PR #526', title: 'Add contribution examples' },
      { kind: 'Issue #638', title: 'Improve keyboard navigation' },
    ],
  },
] as const)('shows candidates for the $scope scope', ({ scope, expected }) => {
  renderPalette({ activeScope: scope })

  expect(getVisibleCandidates()).toEqual(expected)
})

it('shows an empty state when no candidates are available', () => {
  renderPalette({
    candidates: [],
    relatedCandidates: [],
    recentCandidates: [],
  })

  expect(
    Array.from(
      container.querySelectorAll('[role="status"]'),
      (status) => status.textContent,
    ),
  ).toEqual(['No candidates found.'])
})

it('moves through candidates with arrow keys and toggles the active candidate with Enter', () => {
  const onToggleCandidate = vi.fn<(candidate: WaitCandidate) => void>()
  root = createRoot(container)
  act(() => {
    root?.render(<InteractivePalette onToggleCandidate={onToggleCandidate} />)
  })
  const input = container.querySelector<HTMLInputElement>(
    '[aria-label="Search sessions, tasks, issues, and pull requests"]',
  )
  if (input === null) throw new Error('WaitPalette search was not rendered')

  act(() => {
    pressKey(input, 'ArrowDown')
  })
  act(() => {
    pressKey(input, 'ArrowDown')
  })
  act(() => {
    pressKey(input, 'ArrowUp')
  })
  act(() => {
    pressKey(input, 'Enter')
  })

  const snapshot = () => ({
    activeCandidateTitles: Array.from(
      container.querySelectorAll('.wait-palette-row[data-active="true"]'),
      (row) => row.querySelector('strong')?.textContent ?? null,
    ),
    toggledCandidates: onToggleCandidate.mock.calls.map(([candidate]) => ({
      id: candidate.id,
      title: candidate.title,
    })),
    keyboardHints: Array.from(
      container.querySelectorAll('.wait-palette-hints span'),
      (hint) => hint.textContent.replaceAll(/\s+/g, ' ').trim(),
    ).join(' '),
  })
  expect(snapshot()).toEqual({
    activeCandidateTitles: ['Draft the contributor guide'],
    toggledCandidates: [
      { id: 'task-guide', title: 'Draft the contributor guide' },
    ],
    keyboardHints: '↑ ↓ Navigate ↵ Select',
  })
})

it('closes the desktop palette when Escape is pressed', () => {
  const onCancel = vi.fn<() => void>()
  renderPalette({ onCancel })
  const dialog = container.querySelector('[role="dialog"]')
  if (dialog === null) throw new Error('Palette dialog was not rendered')

  act(() => {
    dialog.dispatchEvent(
      new KeyboardEvent('keydown', {
        key: 'Escape',
        bubbles: true,
        cancelable: true,
      }),
    )
  })

  expect(onCancel.mock.calls).toEqual([[]])
})
