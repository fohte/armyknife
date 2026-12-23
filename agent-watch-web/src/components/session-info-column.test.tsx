import { act, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { SessionInfoColumn } from '#components/session-info-column'

function ColumnHarness({ confirming }: { confirming: boolean }) {
  const [open, setOpen] = useState(false)
  const toggle = () => {
    setOpen((current) => !current)
  }
  return (
    <>
      <textarea aria-label="Reply" />
      <SessionInfoColumn
        groups={[]}
        open={open}
        confirming={confirming}
        onToggle={toggle}
      >
        <aside className="session-info" tabIndex={-1}>
          <button type="button">Row</button>
        </aside>
      </SessionInfoColumn>
      {/* Stands in for the ⌘. shortcut. */}
      <button type="button" aria-label="Shortcut" onClick={toggle} />
    </>
  )
}

let container: HTMLDivElement
let root: Root

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  vi.useFakeTimers()
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
})

afterEach(() => {
  act(() => {
    root.unmount()
  })
  container.remove()
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

function render(confirming = false) {
  act(() => {
    root.render(<ColumnHarness confirming={confirming} />)
  })
}

function element(selector: string) {
  const found = container.querySelector<HTMLElement>(selector)
  if (found === null) throw new Error(`Expected ${selector}`)
  return found
}

// Runs the deferred check that follows a focus change.
function run(action: () => void) {
  act(() => {
    action()
  })
  act(() => {
    vi.runAllTimers()
  })
}

function pointer(type: 'pointerover' | 'pointerout', selector: string) {
  run(() => {
    element(selector).dispatchEvent(
      new PointerEvent(type, {
        bubbles: true,
        pointerType: 'mouse',
        relatedTarget: document.body,
      }),
    )
  })
}

const reply = () => element('[aria-label="Reply"]')
const shortcut = () => {
  // A real shortcut leaves the focus where it is.
  run(() => {
    element('[aria-label="Shortcut"]').click()
  })
}

function escape() {
  run(() => {
    element('.session-info').dispatchEvent(
      new KeyboardEvent('keydown', {
        key: 'Escape',
        bubbles: true,
        cancelable: true,
      }),
    )
  })
}

function state() {
  const focused = document.activeElement
  return {
    shown: container.querySelector('.session-info') !== null,
    focused:
      focused === reply()
        ? 'reply'
        : focused?.matches('.session-info') === true
          ? 'column'
          : 'elsewhere',
  }
}

it('shows the column under the pointer without taking the focus', () => {
  render()
  run(() => {
    reply().focus()
  })
  pointer('pointerover', '.session-info-dots')
  const over = state()
  pointer('pointerout', '.session-info-column')

  const snapshot = () => ({ over, left: state() })
  expect(snapshot()).toEqual({
    over: { shown: true, focused: 'reply' },
    left: { shown: false, focused: 'reply' },
  })
})

it.each([
  { name: 'the shortcut', close: shortcut },
  { name: 'Escape', close: escape },
])('returns the focus when $name closes the column', ({ close }) => {
  render()
  run(() => {
    reply().focus()
  })
  shortcut()
  const open = state()
  close()

  const snapshot = () => ({ open, closed: state() })
  expect(snapshot()).toEqual({
    open: { shown: true, focused: 'column' },
    closed: { shown: false, focused: 'reply' },
  })
})

it('stays closed under a resting pointer until the pointer comes back', () => {
  render()
  pointer('pointerover', '.session-info-dots')
  shortcut()
  shortcut()
  pointer('pointerover', '.session-info-dots')
  const resting = state().shown
  pointer('pointerout', '.session-info-column')
  pointer('pointerover', '.session-info-dots')

  const snapshot = () => ({ resting, returned: state().shown })
  expect(snapshot()).toEqual({
    resting: false,
    returned: true,
  })
})

it('closes when the focus leaves the column', () => {
  render()
  run(() => {
    element('.session-info-dots').click()
  })
  const open = state()
  run(() => {
    reply().focus()
  })

  const snapshot = () => ({ open, left: state() })
  expect(snapshot()).toEqual({
    open: { shown: true, focused: 'column' },
    left: { shown: false, focused: 'reply' },
  })
})

it('stays shown while a confirmation from it is open', () => {
  render()
  pointer('pointerover', '.session-info-dots')
  render(true)
  pointer('pointerout', '.session-info-column')
  const confirming = state().shown
  render(false)

  const snapshot = () => ({ confirming, closed: state().shown })
  expect(snapshot()).toEqual({
    confirming: true,
    closed: false,
  })
})
