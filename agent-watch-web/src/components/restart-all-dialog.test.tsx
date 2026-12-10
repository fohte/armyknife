import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { RestartAllDialog } from '#components/restart-all-dialog'

let container: HTMLDivElement
let root: Root | null = null

function dialogText() {
  const dialog = document.querySelector('[role="alertdialog"]')
  if (dialog === null) throw new Error('Expected a rendered dialog')
  return Array.from(
    dialog.querySelectorAll('h2, p, h3, li strong, li span, button'),
    (element) => element.textContent.replace(/\s+/g, ' ').trim(),
  )
}

function renderConfirmation(
  mode: 'immediate' | 'whenIdle',
  targets: readonly { sessionId: string }[],
  onCancel: () => void,
  onConfirm: () => void,
) {
  root = createRoot(container)
  act(() => {
    root?.render(
      <RestartAllDialog
        sessions={[]}
        state={{
          kind: 'confirm',
          mode,
          preview: { targets: [...targets], excluded: [], unknown: [] },
        }}
        onCancel={onCancel}
        onConfirm={onConfirm}
      />,
    )
  })
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
})

afterEach(() => {
  act(() => {
    root?.unmount()
  })
  root = null
  container.remove()
  vi.unstubAllGlobals()
})

it('shows restart counts and names with reasons for every unresolved result', () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <RestartAllDialog
        sessions={[
          { id: 'live-a', title: 'Build the release notes' },
          { id: 'live-b', title: 'Review the new settings' },
          { id: 'excluded', title: 'Check the old worker' },
          { id: 'unknown', title: 'Inspect the terminal link' },
        ]}
        state={{
          kind: 'restart-result',
          mode: 'immediate',
          preview: {
            targets: [{ sessionId: 'live-a' }, { sessionId: 'live-b' }],
            excluded: [
              { sessionId: 'excluded', reason: 'The process exited.' },
            ],
            unknown: [{ sessionId: 'unknown', reason: 'Pane is unavailable.' }],
          },
          response: {
            results: [
              { sessionId: 'live-a', outcome: 'restarted' },
              { sessionId: 'live-b', outcome: 'scheduled' },
              {
                sessionId: 'late-excluded',
                outcome: 'excluded',
                reason: 'No longer live.',
              },
              {
                sessionId: 'failed',
                outcome: 'failed',
                reason: 'Pane is busy.',
              },
            ],
          },
        }}
        onCancel={() => undefined}
        onConfirm={() => undefined}
      />,
    )
  })

  expect(dialogText()).toEqual([
    'Bulk restart results',
    'Restarted 1 · Scheduled 1 · Excluded 2 · Unknown 1 · Failed 1',
    'Excluded',
    'Check the old worker',
    'The process exited.',
    'late-excluded',
    'No longer live.',
    'Could not verify session status',
    'Inspect the terminal link',
    'Pane is unavailable.',
    'Failed',
    'failed',
    'Pane is busy.',
    'Done',
  ])
})

it('shows the count canceled and the reason each cancellation failed', () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <RestartAllDialog
        sessions={[
          { id: 'failed-session', title: 'Review the build pipeline' },
        ]}
        state={{
          kind: 'cancel-result',
          response: {
            cancelled: ['canceled-a', 'canceled-b'],
            failed: [
              {
                sessionId: 'failed-session',
                reason: 'The session is unavailable.',
              },
            ],
          },
        }}
        onCancel={() => undefined}
        onConfirm={() => undefined}
      />,
    )
  })

  expect(dialogText()).toEqual([
    'Scheduled restarts canceled',
    'Canceled 2 scheduled restarts.',
    'Could not cancel',
    'Review the build pipeline',
    'The session is unavailable.',
    'Done',
  ])
})

it('shows which work an immediate restart interrupts', () => {
  const onCancel = vi.fn()
  const onConfirm = vi.fn()
  renderConfirmation(
    'immediate',
    [{ sessionId: 'live-session' }],
    onCancel,
    onConfirm,
  )

  expect(dialogText()).toEqual([
    'Restart all live sessions now?',
    'Immediate restart stops each current turn, background task, and subagent before resuming the same conversation.',
    '1 to restart · 0 excluded · 0 unknown',
    'Cancel',
    'Restart all now',
  ])
})

it('disables immediate restart when no targets are available', () => {
  const onCancel = vi.fn()
  const onConfirm = vi.fn()
  renderConfirmation('immediate', [], onCancel, onConfirm)
  const confirmButton = Array.from(
    document.querySelectorAll<HTMLButtonElement>('[role="alertdialog"] button'),
  ).find((button) => button.textContent.trim() === 'Restart all now')
  if (confirmButton === undefined) {
    throw new Error('Expected a restart button')
  }
  expect(confirmButton.disabled).toBe(true)
})

it('calls the cancel callback when cancel is clicked', () => {
  const onCancel = vi.fn()
  const onConfirm = vi.fn()
  renderConfirmation(
    'whenIdle',
    [{ sessionId: 'live-session' }],
    onCancel,
    onConfirm,
  )
  const buttons = Array.from(
    document.querySelectorAll<HTMLButtonElement>('[role="alertdialog"] button'),
  )
  const cancelButton = buttons.find(
    (button) => button.textContent.trim() === 'Cancel',
  )
  if (cancelButton === undefined) {
    throw new Error('Expected a cancel button')
  }
  act(() => {
    cancelButton.click()
  })

  expect(onCancel.mock.calls).toEqual([[]])
})

it('calls the confirm callback when restart is confirmed', () => {
  const onCancel = vi.fn()
  const onConfirm = vi.fn()
  renderConfirmation(
    'whenIdle',
    [{ sessionId: 'live-session' }],
    onCancel,
    onConfirm,
  )
  const confirmButton = Array.from(
    document.querySelectorAll<HTMLButtonElement>('[role="alertdialog"] button'),
  ).find((button) => button.textContent.trim() === 'Restart all when idle')
  if (confirmButton === undefined) {
    throw new Error('Expected a confirmation button')
  }
  act(() => {
    confirmButton.click()
  })

  expect(onConfirm.mock.calls).toEqual([[]])
})
