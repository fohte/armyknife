import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { SessionRow } from '#components/session-row'
import type { Session, UntilDoneResult } from '#types'

let container: HTMLDivElement
let root: Root | null = null

const session: Session = {
  id: 'sample-session',
  engine: 'codex',
  workType: 'development',
  workTypeDisplay: { icon: 'code', color: '#0c2238' },
  category: 'needs_action',
  isPaused: false,
  kind: 'Question',
  title: 'Review the retry policy',
  preview: 'Should retries stop after three attempts?',
  elapsedSeconds: 125,
  unread: true,
  task: {
    id: 'sample-task',
    number: 17,
    title: 'Improve request reliability',
    priority: 2,
  },
  tasks: [
    {
      id: 'sample-task',
      number: 17,
      title: 'Improve request reliability',
      priority: 2,
    },
    {
      id: 'sample-child-task',
      number: 18,
      title: 'Document the retry policy',
      priority: null,
    },
  ],
  repo: 'sample/service',
  project: 'sample project',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}

function renderRow(
  density: 'full' | 'compact',
  viewSession: Session = session,
  isMobile = false,
) {
  if (root !== null) act(() => root?.unmount())
  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionRow
        session={viewSession}
        density={density}
        isMobile={isMobile}
      />,
    )
  })
}

function horizontalPaddingSnapshot() {
  return Array.from(
    container.querySelectorAll<HTMLElement>('[data-session-row-content]'),
    (row) => {
      const { paddingLeft, paddingRight } = getComputedStyle(row)
      return { paddingLeft, paddingRight }
    },
  )
}

function snapshot() {
  const row = container.querySelector<HTMLElement>('[data-session-row-content]')
  const role = container.querySelector<HTMLElement>('.session-role-icon')
  const task = container.querySelector<HTMLElement>('.session-task')

  return {
    density:
      row?.classList.contains('density-full') === true ? 'full' : 'compact',
    mobile: row?.classList.contains('is-mobile') ?? false,
    title: container.querySelector('.session-title')?.textContent,
    age: container.querySelector('.session-age')?.textContent,
    preview: container.querySelector('.session-preview')?.textContent ?? null,
    role: role?.getAttribute('aria-label'),
    engine: container.querySelector('.session-engine')?.textContent ?? null,
    task: task?.textContent,
    repositoryLines: Array.from(
      container.querySelectorAll('.session-repo-label'),
      (repo) => repo.textContent,
    ),
  }
}

function expectedFullRow(preview: string | null) {
  return {
    density: 'full',
    mobile: false,
    title: 'Review the retry policy',
    age: '2m',
    preview,
    role: 'development',
    engine: 'codex',
    task: 'P2 tq-17 Improve request reliability',
    repositoryLines: ['sample/service'],
  }
}

function vibeIndicatorState() {
  const indicator = container.querySelector(
    '.session-title-line .vibe-indicator',
  )
  return {
    label: indicator?.getAttribute('aria-label'),
    fill: indicator?.querySelector('svg')?.getAttribute('fill'),
  }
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
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

it('hides the waiting reason on compact rows with a gray hourglass', () => {
  renderRow('compact', {
    ...session,
    category: 'waiting',
    kind: null,
    waitingReason: 'Waiting for the checks to finish',
  })

  const icon = container.querySelector<HTMLElement>('.session-row-status')

  const snapshot = () => ({
    label: icon?.getAttribute('aria-label'),
    title: icon?.getAttribute('title'),
    icon: icon?.querySelector('svg')?.classList.contains('lucide-hourglass'),
    preview: container.querySelector('.session-preview')?.textContent ?? null,
  })

  expect(snapshot()).toEqual({
    label: 'Waiting',
    title: 'Waiting',
    icon: true,
    preview: null,
  })
})

it('shows the full Inbox row with role, engine, task and repository', () => {
  renderRow('full')

  expect(snapshot()).toEqual(
    expectedFullRow('Should retries stop after three attempts?'),
  )
})

const failedUntilDoneResult: UntilDoneResult = {
  outcome: 'failed',
  taskId: 'fixture-wait-task',
  targets: [
    {
      id: 'https://example.test/fixture-org/repo/pull/19',
      kind: 'github_pull_request',
      reference: 'https://example.test/fixture-org/repo/pull/19',
      title: 'Handle a retry limit',
      url: 'https://example.test/fixture-org/repo/pull/19',
      state: 'failed',
    },
  ],
  occurredAt: '2030-05-02T10:00:00.000Z',
  reason: 'The pull request closed before merging.',
}

function untilDonePreviewSnapshot() {
  const preview = container.querySelector<HTMLElement>('.session-preview')
  return {
    preview: preview?.textContent ?? null,
    previewOutcome: preview?.getAttribute('data-until-done-outcome') ?? null,
  }
}

it('shows a failed wait preview only while its Needs action marker is set', () => {
  renderRow('full', {
    ...session,
    preview: null,
    untilDoneNeedsAction: true,
    untilDoneResult: failedUntilDoneResult,
  })

  expect(untilDonePreviewSnapshot()).toEqual({
    preview: '! PR #19 was closed without merging · Wait failed',
    previewOutcome: 'failed',
  })

  renderRow('full', {
    ...session,
    preview: null,
    untilDoneNeedsAction: false,
    untilDoneResult: failedUntilDoneResult,
  })

  expect(untilDonePreviewSnapshot()).toEqual({
    preview: null,
    previewOutcome: null,
  })

  renderRow('full', {
    ...session,
    category: 'in_progress',
    preview: null,
    untilDoneNeedsAction: true,
    untilDoneResult: failedUntilDoneResult,
  })

  expect(untilDonePreviewSnapshot()).toEqual({
    preview: null,
    previewOutcome: null,
  })
})

it('shows an active failed wait result ahead of live and Crit previews', () => {
  renderRow('full', {
    ...session,
    preview: 'A new response is ready to review.',
    untilDoneNeedsAction: true,
    untilDoneResult: failedUntilDoneResult,
  })

  expect(untilDonePreviewSnapshot()).toEqual({
    preview: '! PR #19 was closed without merging · Wait failed',
    previewOutcome: 'failed',
  })

  renderRow('full', {
    ...session,
    kind: 'Review',
    isWaitingForCritReview: true,
    waitingReason: 'The design review needs a response.',
    untilDoneNeedsAction: true,
    untilDoneResult: failedUntilDoneResult,
  })

  expect(untilDonePreviewSnapshot()).toEqual({
    preview: '! PR #19 was closed without merging · Wait failed',
    previewOutcome: 'failed',
  })
})

it('hides a resumed wait result after five minutes while the row remains open', () => {
  vi.useFakeTimers()
  vi.setSystemTime(new Date('2030-05-02T10:04:59.000Z'))
  renderRow('full', {
    ...session,
    untilDoneResult: {
      ...failedUntilDoneResult,
      outcome: 'resumed',
      targets: failedUntilDoneResult.targets.map((target) => ({
        ...target,
        state: 'resolved',
      })),
    },
  })

  expect(untilDonePreviewSnapshot()).toEqual({
    preview: '✓ PR #19 was merged · resumed',
    previewOutcome: 'resumed',
  })

  act(() => {
    vi.advanceTimersByTime(1_000)
  })

  expect(untilDonePreviewSnapshot()).toEqual({
    preview: 'Should retries stop after three attempts?',
    previewOutcome: null,
  })
})

it('shows a resumed wait result with a future timestamp inside the window', () => {
  vi.useFakeTimers()
  vi.setSystemTime(new Date('2030-05-02T10:00:00.000Z'))
  renderRow('full', {
    ...session,
    untilDoneResult: {
      ...failedUntilDoneResult,
      outcome: 'resumed',
      occurredAt: '2030-05-02T10:01:00.000Z',
      targets: failedUntilDoneResult.targets.map((target) => ({
        ...target,
        state: 'resolved',
      })),
    },
  })

  expect(untilDonePreviewSnapshot()).toEqual({
    preview: '✓ PR #19 was merged · resumed',
    previewOutcome: 'resumed',
  })
})

function changesRequestedPreviewSnapshot() {
  return {
    ...untilDonePreviewSnapshot(),
    changesRequested: container
      .querySelector('.session-preview')
      ?.getAttribute('data-until-done-changes-requested'),
  }
}

it('shows a resume for changes requested without the success mark', () => {
  renderRow('full', {
    ...session,
    untilDoneResult: {
      ...failedUntilDoneResult,
      outcome: 'resumed',
      occurredAt: '2030-05-02T10:00:00.000Z',
      targets: failedUntilDoneResult.targets.map((target) => ({
        ...target,
        state: 'resolved',
        condition: 'changes_requested',
      })),
    },
  })

  expect(changesRequestedPreviewSnapshot()).toEqual({
    preview: 'PR #19 was not approved · changes requested · resumed',
    previewOutcome: 'resumed',
    changesRequested: 'true',
  })
})

it('keeps horizontal padding in compact list rows', () => {
  renderRow('compact')

  expect(horizontalPaddingSnapshot()).toEqual([
    { paddingLeft: '12px', paddingRight: '12px' },
  ])
})

it.each([
  {
    name: 'shows the reason while waiting for a Crit review',
    isWaitingForCritReview: true,
    kind: 'Review',
    waitingReason: 'Review the retry policy changes',
    preview: 'Review the retry policy changes',
  },
  {
    name: 'keeps the existing preview when the Crit wait has no reason',
    isWaitingForCritReview: true,
    kind: 'Review',
    waitingReason: null,
    preview: 'Should retries stop after three attempts?',
  },
  {
    name: 'keeps the existing preview when a reason is not for a Crit wait',
    isWaitingForCritReview: false,
    kind: 'Review',
    waitingReason: 'Review the retry policy changes',
    preview: 'Should retries stop after three attempts?',
  },
  {
    name: 'keeps the existing preview when the Crit wait reason is blank',
    isWaitingForCritReview: true,
    kind: 'Review',
    waitingReason: '  ',
    preview: 'Should retries stop after three attempts?',
  },
  {
    name: 'keeps the Todo preview while a Crit review waits',
    isWaitingForCritReview: true,
    kind: 'Todo',
    waitingReason: 'Review the retry policy changes',
    preview: 'Should retries stop after three attempts?',
  },
  {
    name: 'keeps the Proposal preview while a Crit review waits',
    isWaitingForCritReview: true,
    kind: 'Proposal',
    waitingReason: 'Review the retry policy changes',
    preview: 'Should retries stop after three attempts?',
  },
])('$name', ({ isWaitingForCritReview, kind, waitingReason, preview }) => {
  renderRow('full', {
    ...session,
    isWaitingForCritReview,
    kind,
    waitingReason,
  })

  expect(snapshot()).toEqual(expectedFullRow(preview))
})

it('keeps the Crit review reason ahead of a folded-to-do preview', () => {
  renderRow('full', {
    ...session,
    isWaitingForCritReview: true,
    kind: 'Review',
    waitingReason: 'Awaiting reviewer feedback',
    todoLaterCount: 1,
    todoLaterTitle: 'Check the alert sound',
  })

  expect(snapshot()).toEqual(
    expectedFullRow(
      'Awaiting reviewer feedback · To-do · later · Check the alert sound',
    ),
  )
})

it('keeps the pending request preview alongside a folded-to-do marker', () => {
  renderRow('full', {
    ...session,
    todoLaterCount: 1,
    todoLaterTitle: 'Check the alert sound',
  })

  expect(snapshot()).toEqual(
    expectedFullRow(
      'Should retries stop after three attempts? · To-do · later · Check the alert sound',
    ),
  )
})

function roleIconSnapshot() {
  const slot = container.querySelector<HTMLElement>('.session-role-icon')
  const icon = slot?.querySelector<HTMLElement>('.codicon') ?? null
  return {
    label: slot?.getAttribute('aria-label') ?? null,
    color: slot?.style.color,
    width: slot === null ? null : getComputedStyle(slot).width,
    icon: icon?.className ?? null,
    iconSize: icon === null ? null : getComputedStyle(icon).fontSize,
  }
}

it.each([
  {
    name: 'draws the configured icon in its color',
    workTypeDisplay: { icon: 'code', color: '#0c2238' },
    isMobile: false,
    expected: {
      label: 'development',
      color: 'rgb(12, 34, 56)',
      width: '12.5px',
      icon: 'codicon codicon-code',
      iconSize: '12.5px',
    },
  },
  {
    name: 'draws a larger default-colored icon on phones',
    workTypeDisplay: { icon: 'ellipsis', color: null },
    isMobile: true,
    expected: {
      label: 'development',
      color: '',
      width: '13.5px',
      icon: 'codicon codicon-ellipsis',
      iconSize: '13.5px',
    },
  },
  {
    name: 'keeps an empty slot without an icon',
    workTypeDisplay: null,
    isMobile: false,
    expected: {
      label: null,
      color: '',
      width: '12.5px',
      icon: null,
      iconSize: null,
    },
  },
])('$name', ({ workTypeDisplay, isMobile, expected }) => {
  renderRow('compact', { ...session, workTypeDisplay }, isMobile)

  expect(roleIconSnapshot()).toEqual(expected)
})

it('shows compact rows without a preview and labels the missing role', () => {
  renderRow('compact', { ...session, workType: null })

  expect(snapshot()).toEqual({
    density: 'compact',
    mobile: false,
    title: 'Review the retry policy',
    age: '2m',
    preview: null,
    role: 'No role',
    engine: 'codex',
    task: 'P2 tq-17 Improve request reliability +1',
    repositoryLines: ['sample/service'],
  })
})

it('keeps the full layout for mobile Inbox rows', () => {
  renderRow('full', session, true)

  expect(snapshot()).toEqual({
    density: 'full',
    mobile: true,
    title: 'Review the retry policy',
    age: '2m',
    preview: 'Should retries stop after three attempts?',
    role: 'development',
    engine: 'codex',
    task: 'P2 tq-17 Improve request reliability',
    repositoryLines: ['sample/service'],
  })
})

it('shows folded to-dos in the Done preview', () => {
  renderRow('full', {
    ...session,
    category: 'done',
    todoLaterCount: 1,
    todoLaterTitle: 'Review the alert sound',
  })

  const previewSnapshot = () => ({
    preview: container.querySelector('.session-preview')?.textContent,
    previewClassName: container.querySelector('.session-preview')?.className,
  })

  expect(previewSnapshot()).toEqual({
    preview:
      'Should retries stop after three attempts? · To-do · later · Review the alert sound',
    previewClassName: 'session-preview',
  })
})

it.each([
  [
    'question',
    'Question',
    'lucide lucide-message-circle-question-mark lucide-message-circle-question session-row-kind-icon session-row-kind-icon--question',
  ],
  [
    'error',
    'Error',
    'lucide lucide-triangle-exclamation-point lucide-alert-triangle lucide-triangle-alert session-row-kind-icon session-row-kind-icon--error',
  ],
  [
    'stopped',
    'Stopped',
    'lucide lucide-circle-pause lucide-pause-circle session-row-kind-icon session-row-kind-icon--stopped',
  ],
  [
    'unknown',
    'SampleKind',
    'lucide lucide-circle-question-mark lucide-help-circle lucide-circle-help session-row-kind-icon session-row-kind-icon--samplekind',
  ],
] as const)('uses the %s kind icon', (_name, kind, expectedClass) => {
  renderRow('compact', { ...session, kind })

  expect(
    container.querySelector('.session-row-kind-icon')?.getAttribute('class'),
  ).toEqual(expectedClass)
})

it.each([
  {
    name: 'enabled',
    mode: { mode: 'enabled' } as const,
    fill: 'currentColor',
  },
  {
    name: 'inherited',
    mode: { mode: 'inherited', parentTitle: 'Fixture parent' } as const,
    fill: 'none',
  },
])('shows the $name vibe state beside the session title', ({ mode, fill }) => {
  renderRow('full', { ...session, vibeMode: mode })
  expect(vibeIndicatorState()).toEqual({
    label:
      mode.mode === 'enabled'
        ? 'Vibe mode on'
        : 'Vibe mode on, inherited from a parent session',
    fill,
  })
})

it('shows the hidden task a search matched and counts the others', () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionRow
        session={session}
        density="compact"
        hits={[
          {
            term: {
              raw: 'document',
              text: 'document',
              joined: 'document',
              number: null,
              tqNumber: false,
            },
            typos: false,
          },
        ]}
      />,
    )
  })

  expect(
    container.querySelector('.session-task')?.getAttribute('title'),
  ).toEqual('— tq-18 Document the retry policy +1')
})

it('highlights a match across the owner and the repository name', () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionRow
        session={session}
        density="compact"
        hits={[
          {
            term: {
              raw: 'sample_service',
              text: 'sample service',
              joined: 'sampleservice',
              number: null,
              tqNumber: false,
            },
            typos: false,
          },
        ]}
      />,
    )
  })

  expect(
    Array.from(
      container.querySelectorAll('.session-repo mark'),
      (mark) => mark.textContent,
    ),
  ).toEqual(['sample', '/', 'service'])
})

it('highlights the matched digits of the task number', () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionRow
        session={session}
        density="compact"
        hits={[
          {
            term: {
              raw: '17',
              text: '17',
              joined: '17',
              number: '17',
              tqNumber: false,
            },
            typos: false,
          },
        ]}
      />,
    )
  })

  expect(
    Array.from(container.querySelectorAll('mark'), (mark) => mark.textContent),
  ).toEqual(['17'])
})
