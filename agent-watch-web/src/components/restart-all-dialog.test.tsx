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

function dialogButton(label: string) {
  const button = Array.from(
    document.querySelectorAll<HTMLButtonElement>('[role="alertdialog"] button'),
  ).find((candidate) => candidate.textContent.trim() === label)
  if (button === undefined) throw new Error(`Expected a "${label}" button`)
  return button
}

function engineSelectionState(select: HTMLSelectElement) {
  return {
    value: select.value,
    options: Array.from(select.options, ({ value, textContent }) => ({
      value,
      label: textContent,
    })),
  }
}

function restartControlState(
  confirmButton: HTMLButtonElement,
  engineSelect: HTMLSelectElement,
) {
  return {
    confirmDisabled: confirmButton.disabled,
    engineDisabled: engineSelect.disabled,
  }
}

function renderConfirmation(
  mode: 'immediate' | 'whenIdle',
  targets: readonly { sessionId: string }[],
  onCancel: () => void,
  onConfirm: () => void,
  onEngineChange: (engine: 'all' | 'claude' | 'codex') => void = () =>
    undefined,
) {
  root = createRoot(container)
  act(() => {
    root?.render(
      <RestartAllDialog
        sessions={[]}
        state={{
          kind: 'confirm',
          mode,
          engine: 'all',
          preview: { targets: [...targets], excluded: [], unknown: [] },
        }}
        onCancel={onCancel}
        onConfirm={onConfirm}
        onEngineChange={onEngineChange}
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
        onEngineChange={() => undefined}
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
        onEngineChange={() => undefined}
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

it('offers every engine filter with All engines selected', () => {
  renderConfirmation(
    'whenIdle',
    [{ sessionId: 'live-session' }],
    () => undefined,
    () => undefined,
  )
  const engineSelect = document.querySelector<HTMLSelectElement>(
    '[aria-label="Engine"]',
  )
  if (engineSelect === null) throw new Error('Expected an engine selector')

  expect(engineSelectionState(engineSelect)).toEqual({
    value: 'all',
    options: [
      { value: 'all', label: 'All engines' },
      { value: 'claude', label: 'Claude Code' },
      { value: 'codex', label: 'Codex' },
    ],
  })
})

it('keeps the confirmation open while the filtered preview refreshes', () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <RestartAllDialog
        sessions={[]}
        state={{
          kind: 'confirm',
          mode: 'whenIdle',
          engine: 'codex',
          preview: { targets: [], excluded: [], unknown: [] },
          previewLoading: true,
        }}
        onCancel={() => undefined}
        onConfirm={() => undefined}
        onEngineChange={() => undefined}
      />,
    )
  })

  const engineSelect = document.querySelector<HTMLSelectElement>(
    '[aria-label="Engine"]',
  )
  if (engineSelect === null) throw new Error('Expected an engine selector')
  expect(dialogText()).toEqual([
    'Restart all live sessions when idle?',
    'Each live session restarts after its current turn, background tasks, subagents, and permission requests finish.',
    'Checking session targets…',
    'Cancel',
    'Restart all when idle',
  ])
  expect(
    restartControlState(dialogButton('Restart all when idle'), engineSelect),
  ).toEqual({ confirmDisabled: true, engineDisabled: false })
})

it('disables immediate restart when no targets are available', () => {
  const onCancel = vi.fn()
  const onConfirm = vi.fn()
  renderConfirmation('immediate', [], onCancel, onConfirm)
  expect(dialogButton('Restart all now').disabled).toBe(true)
})

it('reports the selected engine when the preview filter changes', () => {
  const onEngineChange = vi.fn()
  renderConfirmation(
    'whenIdle',
    [{ sessionId: 'live-session' }],
    () => undefined,
    () => undefined,
    onEngineChange,
  )
  const select = document.querySelector<HTMLSelectElement>(
    '[aria-label="Engine"]',
  )
  if (select === null) throw new Error('Expected an engine selector')
  act(() => {
    select.value = 'claude'
    select.dispatchEvent(new Event('change', { bubbles: true }))
  })

  expect(onEngineChange.mock.calls).toEqual([['claude']])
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
  act(() => {
    dialogButton('Cancel').click()
  })

  expect(onCancel.mock.calls.length).toBe(1)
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
  act(() => {
    dialogButton('Restart all when idle').click()
  })

  expect(onConfirm.mock.calls.length).toBe(1)
})
