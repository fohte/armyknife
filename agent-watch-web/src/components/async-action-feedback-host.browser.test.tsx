import { act, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { page } from 'vitest/browser'

import { type AsyncAction, formatAsyncActionTime } from '#async-action-feedback'
import { AsyncActionFeedbackHost } from '#components/async-action-feedback-host'

const failedMerge: AsyncAction = {
  id: 1,
  sessionId: 'example-session',
  sessionTitle: 'Example session',
  kind: 'merge',
  status: 'mergeFailed',
  pullRequestNumber: 42,
  pullRequestOwner: 'example-org',
  pullRequestRepo: 'example-repo',
  error: 'The example branch changed after confirmation.',
  createdAt: 1_800_000_000_003,
}

const phoneActivityActions: AsyncAction[] = [
  failedMerge,
  {
    id: 2,
    sessionId: 'example-session',
    sessionTitle: 'Example session',
    kind: 'merge',
    pullRequestNumber: 43,
    status: 'merged',
    createdAt: 1_800_000_000_002,
  },
  {
    id: 3,
    sessionId: 'example-session',
    sessionTitle: 'Example session',
    kind: 'merge',
    pullRequestNumber: 44,
    status: 'merging',
    createdAt: 1_800_000_000_001,
  },
] satisfies readonly AsyncAction[]

function ActivityHarness({
  actions,
  calls,
  toastIds = [],
}: {
  actions: readonly AsyncAction[]
  calls: string[]
  toastIds?: number[]
}) {
  const [activityOpen, setActivityOpen] = useState(true)
  return (
    <AsyncActionFeedbackHost
      actions={actions}
      toastIds={toastIds}
      activityOpen={activityOpen}
      toastBottomOffset={null}
      selectedActionId={actions[0]?.id ?? null}
      retry={() => {
        calls.push('retry')
      }}
      dismissToast={() => undefined}
      cancel={(id) => {
        calls.push(`cancel ${String(id)}`)
      }}
      clearFinished={() => undefined}
      openActivity={() => undefined}
      closeActivity={() => {
        calls.push('close')
        setActivityOpen(false)
      }}
      closeWithWorktree={() => undefined}
      discardChanges={() => {
        calls.push('discard')
      }}
      reviewDiscardAgain={() => {
        calls.push('review-again')
      }}
      openInTerminal={() => undefined}
      showCommandOutput={() => {
        calls.push('show-output')
      }}
    />
  )
}

let root: Root | null = null
let container: HTMLDivElement

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
})

afterEach(() => {
  act(() => {
    root?.unmount()
  })
  root = null
  document.body.innerHTML = ''
})

it.each([
  { name: 'while composing', init: { isComposing: true } },
  { name: 'that confirms a composition', init: { keyCode: 229 } },
])('closes Activity on Escape but not on one $name', ({ init }) => {
  const calls: string[] = []
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
  act(() => {
    root?.render(<ActivityHarness actions={[failedMerge]} calls={calls} />)
  })
  const pressEscape = (eventInit: KeyboardEventInit) => {
    act(() => {
      document.body.dispatchEvent(
        new KeyboardEvent('keydown', {
          key: 'Escape',
          bubbles: true,
          ...eventInit,
        }),
      )
    })
  }

  pressEscape(init)
  const afterImeEscape = [...calls]
  pressEscape({})

  const snapshot = () => ({ afterImeEscape, afterEscape: calls })
  expect(snapshot()).toEqual({ afterImeEscape: [], afterEscape: ['close'] })
})

it('closes Activity before retrying a failed action', () => {
  const calls: string[] = []
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
  act(() => {
    root?.render(<ActivityHarness actions={[failedMerge]} calls={calls} />)
  })

  act(() => {
    container
      .querySelector<HTMLButtonElement>('.async-action-activity-list button')
      ?.click()
  })

  const snapshot = () => ({
    calls,
    activityOpen: container.querySelector('[aria-label="Activity"]') !== null,
  })
  expect(snapshot()).toEqual({
    calls: ['close', 'retry'],
    activityOpen: false,
  })
})

it('closes Activity before opening discard and review-again dialogs', () => {
  const calls: string[] = []
  const closeFailure: AsyncAction = {
    id: 20,
    sessionId: 'example-session',
    sessionTitle: 'Example session',
    kind: 'close',
    status: 'closeFailed',
    discardable: true,
    checks: {
      path: '/worktrees/example-project',
      files: ['src/example.ts'],
      changes: [{ status: 'M', path: 'src/example.ts' }],
      commits: [],
      branch: 'feature/example-work',
      merged: true,
      reason: null,
      processes: [],
      commitInspectionUnavailable: false,
      processInspectionUnavailable: false,
      worktrees: [
        {
          sessionId: 'example-session',
          path: '/worktrees/example-project',
          changes: [{ status: 'M', path: 'src/example.ts' }],
          commits: [],
          commitInspectionUnavailable: false,
          branch: 'feature/example-work',
        },
      ],
    },
    createdAt: 1_800_000_000_020,
  }
  const discardFailure: AsyncAction = {
    id: 21,
    sessionId: 'example-session',
    sessionTitle: 'Example session',
    kind: 'discard',
    status: 'deleteChanged',
    createdAt: 1_800_000_000_021,
  }
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
  act(() => {
    root?.render(<ActivityHarness actions={[closeFailure]} calls={calls} />)
  })
  const discardButton = Array.from(
    container.querySelectorAll<HTMLButtonElement>(
      '.async-action-activity-list button',
    ),
  ).find((button) => button.textContent === 'Discard changes…')
  if (discardButton === undefined) {
    throw new Error('Expected the discard action in Activity')
  }
  act(() => {
    discardButton.click()
  })

  const discardActivityOpen =
    container.querySelector('[aria-label="Activity"]') !== null
  act(() => {
    root?.unmount()
  })
  root = createRoot(container)
  act(() => {
    root?.render(<ActivityHarness actions={[discardFailure]} calls={calls} />)
  })
  const reviewAgainButton = Array.from(
    container.querySelectorAll<HTMLButtonElement>(
      '.async-action-activity-list button',
    ),
  ).find((button) => button.textContent === 'Review again')
  if (reviewAgainButton === undefined) {
    throw new Error('Expected the review-again action in Activity')
  }
  act(() => {
    reviewAgainButton.click()
  })

  const snapshot = () => ({
    calls,
    discardActivityOpen,
    reviewActivityOpen:
      container.querySelector('[aria-label="Activity"]') !== null,
  })
  expect(snapshot()).toEqual({
    calls: ['close', 'discard', 'close', 'review-again'],
    discardActivityOpen: false,
    reviewActivityOpen: false,
  })
})

it('cancels a running command from its toast and its Activity row', () => {
  const action: AsyncAction = {
    id: 11,
    sessionId: 'example-session',
    sessionTitle: 'Example session',
    kind: 'command',
    command: "printf 'sample output'",
    status: 'runningCommand',
    createdAt: 1_800_000_000_004,
  }
  const calls: string[] = []
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
  act(() => {
    root?.render(
      <ActivityHarness
        actions={[action]}
        calls={calls}
        toastIds={[action.id]}
      />,
    )
  })

  for (const list of ['toast-stack', 'activity-list']) {
    act(() => {
      container
        .querySelector<HTMLButtonElement>(
          `.async-action-${list} .async-action-controls--cancel button`,
        )
        ?.click()
    })
  }

  expect(calls).toEqual(['cancel 11', 'cancel 11'])
})

it('shows command output as the only command failure action', () => {
  const action: AsyncAction = {
    id: 9,
    sessionId: 'example-session',
    sessionTitle: 'Example session',
    kind: 'command',
    command: "printf 'sample output'",
    status: 'commandFailed',
    exitCode: 124,
    createdAt: 1_800_000_000_004,
  }
  const calls: string[] = []
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
  act(() => {
    root?.render(<ActivityHarness actions={[action]} calls={calls} />)
  })

  const beforeClick = {
    actionText: container.querySelector(
      '.async-action-activity-list .async-action-item',
    )?.textContent,
    buttons: Array.from(
      container.querySelectorAll('.async-action-activity-list button'),
      (button) => button.textContent,
    ),
    commandTag: container.querySelector('.async-action-activity-list code')
      ?.textContent,
  }
  act(() => {
    container
      .querySelector<HTMLButtonElement>('.async-action-activity-list button')
      ?.click()
  })

  const snapshot = () => ({
    beforeClick,
    calls,
    activityOpen: container.querySelector('[aria-label="Activity"]') !== null,
  })
  expect(snapshot()).toEqual({
    beforeClick: {
      actionText: `Command failed · exit 124printf 'sample output'Show output${formatAsyncActionTime(action.createdAt)}`,
      buttons: ['Show output'],
      commandTag: "printf 'sample output'",
    },
    calls: ['close', 'show-output'],
    activityOpen: false,
  })
})

it('uses the full toast width for the Show output button on an iPhone', async () => {
  await page.viewport(390, 844)
  const action: AsyncAction = {
    id: 10,
    sessionId: 'example-session',
    sessionTitle: 'Example session',
    kind: 'command',
    command: "printf 'sample output'",
    status: 'commandFailed',
    exitCode: 1,
    createdAt: 1_800_000_000_004,
  }
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
  act(() => {
    root?.render(
      <AsyncActionFeedbackHost
        actions={[action]}
        toastIds={[action.id]}
        activityOpen={false}
        toastBottomOffset={null}
        selectedActionId={null}
        retry={() => undefined}
        dismissToast={() => undefined}
        cancel={() => undefined}
        clearFinished={() => undefined}
        openActivity={() => undefined}
        closeActivity={() => undefined}
        closeWithWorktree={() => undefined}
        openInTerminal={() => undefined}
        showCommandOutput={() => undefined}
      />,
    )
  })

  const controls = container.querySelector<HTMLElement>(
    '.async-action-toast-stack .async-action-controls--command-output',
  )
  const button = controls?.querySelector<HTMLButtonElement>('button')
  if (controls === null || button === null || button === undefined) {
    throw new Error('The phone command toast output action is missing')
  }
  const controlsRect = controls.getBoundingClientRect()
  const buttonRect = button.getBoundingClientRect()
  const snapshot = () => ({
    buttonFillsControls: buttonRect.width === controlsRect.width,
    buttonStartsWithControls: buttonRect.left === controlsRect.left,
  })
  expect(snapshot()).toEqual({
    buttonFillsControls: true,
    buttonStartsWithControls: true,
  })
})

it('fits the empty phone sheet to its content and shows the dimmed backdrop', async () => {
  await page.viewport(390, 844)
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
  act(() => {
    root?.render(<ActivityHarness actions={[]} calls={[]} />)
  })

  const dialog = container.querySelector<HTMLElement>('.async-action-activity')
  const backdrop = container.querySelector<HTMLElement>(
    '.async-action-activity-backdrop',
  )
  const close = container.querySelector<HTMLButtonElement>(
    '.async-action-activity-close',
  )
  if (dialog === null || backdrop === null || close === null) {
    throw new Error('The empty phone Activity sheet is missing')
  }

  const snapshot = () => ({
    emptyMessages: Array.from(
      dialog.querySelectorAll('.async-action-empty p'),
      (paragraph) => paragraph.textContent,
    ),
    contentSized: dialog.getBoundingClientRect().height < 300,
    closeButtonHeight: close.getBoundingClientRect().height,
    backdropColor: getComputedStyle(backdrop).backgroundColor,
  })
  expect(snapshot()).toEqual({
    emptyMessages: [
      'No recent activity.',
      'Merge, Close and command results appear here.',
    ],
    contentSized: true,
    closeButtonHeight: 44,
    backdropColor: 'rgba(0, 0, 0, 0.55)',
  })
})

it('shows the full failed action and Retry in the expanded phone sheet', async () => {
  await page.viewport(390, 844)
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
  act(() => {
    root?.render(<ActivityHarness actions={phoneActivityActions} calls={[]} />)
  })

  const dialog = container.querySelector<HTMLElement>('.async-action-activity')
  const list = container.querySelector<HTMLElement>(
    '.async-action-activity-list',
  )
  const error = container.querySelector<HTMLElement>('.async-action-error')
  const retry = container.querySelector<HTMLButtonElement>(
    '.async-action-activity-list button',
  )
  if (dialog === null || list === null || error === null || retry === null) {
    throw new Error('The failed phone Activity entry is missing')
  }

  const dialogRect = dialog.getBoundingClientRect()
  const retryRect = retry.getBoundingClientRect()
  const content = container.querySelector<HTMLElement>(
    '.async-action-activity-list .async-action-item-content',
  )
  if (content === null) {
    throw new Error('The failed phone Activity content is missing')
  }
  const contentRect = content.getBoundingClientRect()
  const snapshot = () => ({
    fullError: error.textContent,
    retryLeftAligned: retryRect.left === contentRect.left,
    retryUsesCompactWidth: retryRect.width < contentRect.width / 3,
    retryVisible:
      retryRect.height >= 44 &&
      retryRect.top >= dialogRect.top &&
      retryRect.bottom <= dialogRect.bottom,
    allRowsFit: list.scrollHeight === list.clientHeight,
    sheetUnderViewport: dialogRect.height < 844,
  })
  expect(snapshot()).toEqual({
    fullError: 'The example branch changed after confirmation.',
    retryLeftAligned: true,
    retryUsesCompactWidth: true,
    retryVisible: true,
    allRowsFit: true,
    sheetUnderViewport: true,
  })
})

it('positions the toast stack at the supplied screen offset', () => {
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
  act(() => {
    root?.render(
      <AsyncActionFeedbackHost
        actions={[failedMerge]}
        toastIds={[failedMerge.id]}
        activityOpen={false}
        toastBottomOffset={200}
        selectedActionId={null}
        retry={() => undefined}
        dismissToast={() => undefined}
        cancel={() => undefined}
        clearFinished={() => undefined}
        openActivity={() => undefined}
        closeActivity={() => undefined}
        closeWithWorktree={() => undefined}
        openInTerminal={() => undefined}
        showCommandOutput={() => undefined}
      />,
    )
  })

  const stack = document.querySelector<HTMLElement>('.async-action-toast-stack')
  expect(stack === null ? null : getComputedStyle(stack).bottom).toEqual(
    '200px',
  )
})

it('anchors desktop toast stacks to the lower left and preserves phone positioning', async () => {
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
  await page.viewport(1440, 900)
  act(() => {
    root?.render(
      <AsyncActionFeedbackHost
        actions={[failedMerge]}
        toastIds={[failedMerge.id]}
        activityOpen={false}
        toastBottomOffset={null}
        selectedActionId={null}
        retry={() => undefined}
        dismissToast={() => undefined}
        cancel={() => undefined}
        clearFinished={() => undefined}
        openActivity={() => undefined}
        closeActivity={() => undefined}
        closeWithWorktree={() => undefined}
        openInTerminal={() => undefined}
        showCommandOutput={() => undefined}
      />,
    )
  })
  const desktopStack = container.querySelector<HTMLElement>(
    '.async-action-toast-stack',
  )
  if (desktopStack === null) {
    throw new Error('Expected the desktop toast stack')
  }
  const desktop = {
    left: getComputedStyle(desktopStack).left,
    bottom: getComputedStyle(desktopStack).bottom,
    flexDirection: getComputedStyle(desktopStack).flexDirection,
    width: getComputedStyle(desktopStack).width,
    maxHeight: getComputedStyle(desktopStack).maxHeight,
  }

  await page.viewport(720, 844)
  const tablet = {
    right: getComputedStyle(desktopStack).right,
    bottom: getComputedStyle(desktopStack).bottom,
    flexDirection: getComputedStyle(desktopStack).flexDirection,
    width: getComputedStyle(desktopStack).width,
    maxHeight: getComputedStyle(desktopStack).maxHeight,
  }

  await page.viewport(390, 844)
  const phone = {
    left: getComputedStyle(desktopStack).left,
    right: getComputedStyle(desktopStack).right,
    bottom: getComputedStyle(desktopStack).bottom,
    flexDirection: getComputedStyle(desktopStack).flexDirection,
    width: getComputedStyle(desktopStack).width,
    maxHeight: getComputedStyle(desktopStack).maxHeight,
  }

  const snapshot = () => ({ desktop, tablet, phone })
  expect(snapshot()).toEqual({
    desktop: {
      left: '16px',
      bottom: '16px',
      flexDirection: 'column-reverse',
      width: '360px',
      maxHeight: '868px',
    },
    tablet: {
      right: '16px',
      bottom: '112px',
      flexDirection: 'column',
      width: '360px',
      maxHeight: '716px',
    },
    phone: {
      left: '16px',
      right: '16px',
      bottom: '112px',
      flexDirection: 'column',
      width: '358px',
      maxHeight: '716px',
    },
  })
})
