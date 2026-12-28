import '#index.css'

import { act, type ReactNode } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, onTestFinished, vi } from 'vitest'
import { page, userEvent } from 'vitest/browser'

import { ConfirmDialog } from '#components/confirm-dialog'
import { PullRequestMergeConfirmation } from '#components/pull-request-merge-confirmation'
import { RestartAllDialog } from '#components/restart-all-dialog'
import { RestartSessionConfirmation } from '#components/restart-session-confirmation'
import { SessionCloseConfirmation } from '#components/session-close-confirmation'
import { SessionDiscardConfirmation } from '#components/session-discard-confirmation'
import { VibePanel } from '#components/vibe-panel'
import type { RestartAllDialogState } from '#restart-all-types'
import type { Session } from '#types'

let container: HTMLDivElement
let root: Root | null = null

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.unstubAllGlobals()
})

it('keeps a pending dialog open and stops Escape from reaching global shortcuts', () => {
  const onCancel = vi.fn()
  const onConfirm = vi.fn()
  const globalKeyDown = vi.fn()
  window.addEventListener('keydown', globalKeyDown)
  act(() => {
    root?.render(
      <ConfirmDialog
        title="Confirm action?"
        confirmLabel="Confirm"
        pending
        onCancel={onCancel}
        onConfirm={onConfirm}
      />,
    )
  })

  act(() => {
    document
      .querySelector<HTMLButtonElement>('.confirm-dialog-confirm')
      ?.dispatchEvent(
        new KeyboardEvent('keydown', {
          key: 'Escape',
          bubbles: true,
          cancelable: true,
        }),
      )
  })
  window.removeEventListener('keydown', globalKeyDown)

  const snapshot = () => ({
    cancelCalls: onCancel.mock.calls.length,
    confirmCalls: onConfirm.mock.calls.length,
    globalKeyDownCalls: globalKeyDown.mock.calls.length,
  })
  expect(snapshot()).toEqual({
    cancelCalls: 0,
    confirmCalls: 0,
    globalKeyDownCalls: 0,
  })
})

it('renders mobile confirmation details inside a bottom sheet', () => {
  act(() => {
    root?.render(
      <ConfirmDialog
        title="Confirm the merge?"
        confirmLabel="Confirm merge"
        mobile
        portal={false}
        onCancel={() => undefined}
        onConfirm={() => undefined}
      >
        <code className="pull-request-merge-head-sha">fixture-head-sha</code>
        <dl className="sample-details">
          <dt>Working directory</dt>
          <dd>
            <code>/workspace/example</code>
          </dd>
          <dt>Command</dt>
          <dd>
            <pre>git status --short</pre>
          </dd>
        </dl>
      </ConfirmDialog>,
    )
  })

  const snapshot = () => ({
    backdrop: container.querySelector('.confirm-dialog-backdrop')?.className,
    head: container.querySelector('.pull-request-merge-head-sha')?.textContent,
    details: Array.from(
      container.querySelectorAll('.sample-details dt, .sample-details dd'),
      (element) => element.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    backdrop: 'confirm-dialog-backdrop confirm-dialog-backdrop--mobile',
    head: 'fixture-head-sha',
    details: [
      'Working directory',
      '/workspace/example',
      'Command',
      'git status --short',
    ],
  })
})

it('activates the cancel action when Enter is pressed on the cancel button', async () => {
  const onCancel = vi.fn()
  const onConfirm = vi.fn()
  act(() => {
    root?.render(
      <ConfirmDialog
        title="Confirm action?"
        confirmLabel="Confirm"
        onCancel={onCancel}
        onConfirm={onConfirm}
      />,
    )
  })

  const cancelButton = Array.from(document.querySelectorAll('button')).find(
    (button) => button.textContent === 'Cancel',
  )
  if (cancelButton === undefined) throw new Error('Expected Cancel button')

  await act(async () => {
    cancelButton.focus()
    await userEvent.keyboard('{Enter}')
  })

  const snapshot = () => ({
    cancelCalls: onCancel.mock.calls.length,
    confirmCalls: onConfirm.mock.calls.length,
  })
  expect(snapshot()).toEqual({
    cancelCalls: 1,
    confirmCalls: 0,
  })
})

const session: Session = {
  id: 'sample-session',
  category: 'done',
  isPaused: false,
  kind: null,
  title: 'Sample session',
  preview: null,
  elapsedSeconds: 0,
  unread: false,
  task: null,
  repo: 'sample-repo',
  project: 'sample-project',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}

const restartAllState: RestartAllDialogState = {
  kind: 'confirm',
  mode: 'immediate',
  engine: 'all',
  preview: {
    targets: [{ sessionId: session.id, engine: 'claude' }],
    stopped: [],
    excluded: [],
    unknown: [],
  },
}

const confirmationCases: {
  name: string
  actionButtonCount: number
  additionalMobileWidths?: readonly number[]
  render: (mobile: boolean) => ReactNode
}[] = [
  {
    name: 'merge',
    actionButtonCount: 2,
    render: (mobile) => (
      <PullRequestMergeConfirmation
        number={123}
        repository="sample/repo"
        headSha="abc1234"
        merging={false}
        mobile={mobile}
        onCancel={() => undefined}
        onConfirm={() => undefined}
      />
    ),
  },
  {
    name: 'restart',
    actionButtonCount: 2,
    render: (mobile) => (
      <RestartSessionConfirmation
        session={{
          category: 'in_progress',
          kind: null,
          title: 'Sample session',
        }}
        mobile={mobile}
        onCancel={() => undefined}
        onConfirm={() => undefined}
      />
    ),
  },
  {
    name: 'restart all',
    actionButtonCount: 2,
    render: (mobile) => (
      <RestartAllDialog
        state={restartAllState}
        mobile={mobile}
        onCancel={() => undefined}
        onConfirm={() => undefined}
        onEngineChange={() => undefined}
        onUpdateToLatestModelChange={() => undefined}
      />
    ),
  },
  {
    name: 'close',
    actionButtonCount: 3,
    render: (mobile) => (
      <SessionCloseConfirmation
        session={session}
        children={[{ ...session, id: 'sample-child-session' }]}
        runningWork={{ status: 'failed' }}
        mobile={mobile}
        onCancel={() => undefined}
        onConfirm={() => undefined}
      />
    ),
  },
  {
    name: 'discard changes',
    actionButtonCount: 2,
    additionalMobileWidths: [760],
    render: (mobile) => (
      <SessionDiscardConfirmation
        sessionName="Sample session"
        worktrees={[
          {
            sessionId: session.id,
            sessionName: 'Sample worktree',
            branchName: 'feature/sample-work',
            worktreePath: '/workspace/sample-work',
            changes: Array.from({ length: 6 }, (_, index) => ({
              status: 'M' as const,
              path: `src/sample-file-${String(index + 1)}.ts`,
            })),
            commits: [],
          },
        ]}
        mobile={mobile}
        onCancel={() => undefined}
        onDiscard={() => undefined}
      />
    ),
  },
  {
    name: 'vibe mode',
    actionButtonCount: 2,
    render: (mobile) => (
      <VibePanel
        mode={{ mode: 'disabled' }}
        repo="sample-repo"
        isMobile={mobile}
        onClose={() => undefined}
        onChange={() => undefined}
      />
    ),
  },
]

it.each(confirmationCases)(
  'uses the expected action button heights for the $name confirmation',
  async ({ actionButtonCount, additionalMobileWidths, render }) => {
    const { innerWidth, innerHeight } = window
    onTestFinished(() => page.viewport(innerWidth, innerHeight))

    const heights = {
      pc: [] as number[],
      iphone: [] as number[],
      additionalMobile: [] as number[][],
    }
    for (const viewport of [
      { name: 'pc' as const, width: 1280, mobile: false },
      { name: 'iphone' as const, width: 390, mobile: true },
    ]) {
      await page.viewport(viewport.width, 844)
      act(() => {
        root?.render(render(viewport.mobile))
      })
      heights[viewport.name] = Array.from(
        document.querySelectorAll<HTMLButtonElement>(
          '.confirm-dialog-actions button',
        ),
        (button) => button.getBoundingClientRect().height,
      )
    }
    for (const width of additionalMobileWidths ?? []) {
      await page.viewport(width, 844)
      act(() => {
        root?.render(render(true))
      })
      heights.additionalMobile.push(
        Array.from(
          document.querySelectorAll<HTMLButtonElement>(
            '.confirm-dialog-actions button',
          ),
          (button) => button.getBoundingClientRect().height,
        ),
      )
    }

    expect(heights).toEqual({
      pc: Array.from({ length: actionButtonCount }, () => 26),
      iphone: Array.from({ length: actionButtonCount }, () => 44),
      additionalMobile: Array.from(
        { length: additionalMobileWidths?.length ?? 0 },
        () => Array.from({ length: actionButtonCount }, () => 44),
      ),
    })
  },
)
