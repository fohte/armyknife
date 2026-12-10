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
