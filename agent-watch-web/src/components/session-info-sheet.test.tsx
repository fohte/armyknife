import { act, type ReactNode } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import {
  AsyncActionFeedbackProvider,
  useAsyncActionStarter,
} from '#async-action-feedback'
import { SessionInfoSheet } from '#components/session-info-sheet'
import { SessionInfoSheetSummary } from '#components/session-info-sheet-summary'

let container: HTMLDivElement
let root: Root

function render(node: ReactNode) {
  act(() => {
    root.render(node)
  })
}

function element(selector: string) {
  const found = container.querySelector<HTMLElement>(selector)
  if (found === null) throw new Error(`Expected ${selector}`)
  return found
}

function pointer(
  target: Element,
  type: string,
  clientY: number,
  pointerId = 1,
) {
  act(() => {
    target.dispatchEvent(
      new PointerEvent(type, { bubbles: true, pointerId, clientY }),
    )
  })
}

function sheet(onClose: () => void) {
  return (
    <SessionInfoSheet title="Fixture session" onClose={onClose}>
      <p>Fixture info</p>
    </SessionInfoSheet>
  )
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  // Synthetic events have no active pointer to capture.
  vi.spyOn(Element.prototype, 'setPointerCapture').mockImplementation(
    () => undefined,
  )
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
})

afterEach(() => {
  act(() => {
    root.unmount()
  })
  container.remove()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

it('closes from the close button', () => {
  const onClose = vi.fn()
  render(sheet(onClose))

  act(() => {
    element('[aria-label="Close session info"]').click()
  })

  expect(onClose.mock.calls).toEqual([[]])
})

it.each([
  {
    description: 'leaves a short title to the swipe',
    title: 'Fixture session',
    expected: { overflowY: 'visible', contentKeepsHalf: true },
  },
  {
    description: 'scrolls a very long title and keeps room for the content',
    title: 'Review recurring delivery failures '.repeat(80),
    expected: { overflowY: 'auto', contentKeepsHalf: true },
  },
])('$description', ({ title, expected }) => {
  render(
    <SessionInfoSheet title={title} onClose={() => undefined}>
      <p>Fixture info</p>
    </SessionInfoSheet>,
  )
  const heading = element('.session-info-sheet-handle h2')
  const dialog = element('[role="dialog"]')
  const content = element('.session-info-sheet-content')

  const snapshot = () => ({
    overflowY: window.getComputedStyle(heading).overflowY,
    contentKeepsHalf: content.clientHeight > dialog.clientHeight / 2,
  })
  expect(snapshot()).toEqual(expected)
})

it.each([
  {
    description: 'closes after an 80px downward swipe on the handle',
    target: '.session-info-sheet-handle h2',
    distance: 80,
    release: 'pointerup',
    expected: {
      closes: 1,
      whileDragging: 'translateY(80px)',
      // The mocked close leaves the sheet mounted.
      afterRelease: 'translateY(80px)',
    },
  },
  {
    description: 'snaps back after a 79px downward swipe on the handle',
    target: '.session-info-sheet-handle h2',
    distance: 79,
    release: 'pointerup',
    expected: {
      closes: 0,
      whileDragging: 'translateY(79px)',
      afterRelease: '',
    },
  },
  {
    description: 'snaps back when the swipe is cancelled',
    target: '.session-info-sheet-handle h2',
    distance: 120,
    release: 'pointercancel',
    expected: {
      closes: 0,
      whileDragging: 'translateY(120px)',
      afterRelease: '',
    },
  },
  {
    description: 'does not move for an upward swipe on the handle',
    target: '.session-info-sheet-handle h2',
    distance: -120,
    release: 'pointerup',
    expected: { closes: 0, whileDragging: '', afterRelease: '' },
  },
  {
    description: 'leaves a downward swipe on the content to scrolling',
    target: '.session-info-sheet-content p',
    distance: 120,
    release: 'pointerup',
    expected: { closes: 0, whileDragging: '', afterRelease: '' },
  },
])('$description', ({ target, distance, release, expected }) => {
  const onClose = vi.fn()
  render(sheet(onClose))
  const start = element(target)
  const dialog = element('[role="dialog"]')

  pointer(start, 'pointerdown', 200)
  pointer(start, 'pointermove', 200 + distance)
  const whileDragging = dialog.style.transform
  pointer(start, release, 200 + distance)

  const snapshot = () => ({
    closes: onClose.mock.calls.length,
    whileDragging,
    afterRelease: dialog.style.transform,
  })
  expect(snapshot()).toEqual(expected)
})

it('keeps the drag when a second finger touches the handle', () => {
  const onClose = vi.fn()
  render(sheet(onClose))
  const handle = element('.session-info-sheet-handle h2')
  const dialog = element('[role="dialog"]')

  pointer(handle, 'pointerdown', 200)
  pointer(handle, 'pointerdown', 260, 2)
  pointer(handle, 'pointercancel', 260, 2)
  pointer(handle, 'pointermove', 290)
  const whileDragging = dialog.style.transform
  pointer(handle, 'pointerup', 290)

  const snapshot = () => ({
    closes: onClose.mock.calls.length,
    whileDragging,
  })
  expect(snapshot()).toEqual({ closes: 1, whileDragging: 'translateY(90px)' })
})

it('keeps the worktree path popup above the sheet and stays open when it is pressed', async () => {
  const onClose = vi.fn()
  render(
    <SessionInfoSheet title="Fixture session" onClose={onClose}>
      <SessionInfoSheetSummary
        session={{
          parent: null,
          repo: 'example/service',
          branch: 'feature/sample',
          worktreePath: '/work/example/service',
        }}
        usage={null}
        onSelectSession={() => undefined}
        worktreePathTooltipOpen
      />
    </SessionInfoSheet>,
  )
  const popup = () =>
    document.querySelector('.conversation-worktree-path-popup')
  const onTop = await vi.waitUntil(() => {
    const box = popup()?.getBoundingClientRect()
    return (
      box !== undefined &&
      popup()?.contains(
        document.elementFromPoint(
          box.x + box.width / 2,
          box.y + box.height / 2,
        ),
      )
    )
  })

  act(() => {
    popup()?.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }))
  })

  const snapshot = () => ({ onTop, closes: onClose.mock.calls.length })
  expect(snapshot()).toEqual({ onTop: true, closes: 0 })
})

function FailedActionStarter() {
  const start = useAsyncActionStarter(() => undefined)
  return (
    <button
      className="start-failed-merge"
      type="button"
      onClick={() => {
        start({
          kind: 'merge',
          sessionId: 'fixture-session',
          sessionTitle: 'Fixture session',
          pullRequestNumber: 42,
          run: () =>
            Promise.resolve({
              status: 'mergeFailed',
              error: 'The pull request head changed.',
            }),
        })
      }}
    >
      Start failed merge
    </button>
  )
}

it('keeps the toasts above the open sheet and stays open when one is pressed', async () => {
  const onClose = vi.fn()
  const view = (open: boolean) => (
    <AsyncActionFeedbackProvider>
      <FailedActionStarter />
      {open ? sheet(onClose) : null}
    </AsyncActionFeedbackProvider>
  )
  render(view(true))
  await act(async () => {
    element('.start-failed-merge').click()
    await Promise.resolve()
  })

  pointer(
    element('.async-action-toast-stack .async-action-item'),
    'pointerdown',
    0,
  )
  const offsetWhileOpen = element('.async-action-toast-stack').style.bottom
  render(view(false))

  const snapshot = () => ({
    closes: onClose.mock.calls.length,
    offsetWhileOpen,
    offsetAfterClose: element('.async-action-toast-stack').style.bottom,
  })
  expect(snapshot()).toEqual({
    closes: 0,
    offsetWhileOpen: '30px',
    offsetAfterClose: '',
  })
})
