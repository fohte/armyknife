import { act, useState } from 'react'
import { createPortal } from 'react-dom'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { SessionInfoColumn } from '#components/session-info-column'

function ColumnHarness({
  confirming,
  withRow,
}: {
  confirming: boolean
  withRow: boolean
}) {
  const [open, setOpen] = useState(false)
  const [portalTarget, setPortalTarget] = useState<HTMLDivElement | null>(null)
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
          {withRow ? (
            <button type="button" aria-label="Row">
              Row
            </button>
          ) : null}
          <div ref={setPortalTarget} />
        </aside>
      </SessionInfoColumn>
      {/* The pull request rows come from outside the column like this. */}
      {portalTarget === null
        ? null
        : createPortal(
            <button type="button" aria-label="Portal row">
              Portal row
            </button>,
            portalTarget,
          )}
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

function render({ confirming = false, withRow = true } = {}) {
  act(() => {
    root.render(<ColumnHarness confirming={confirming} withRow={withRow} />)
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

function pointer(type: 'pointerenter' | 'pointerleave') {
  run(() => {
    element('.session-info-column').dispatchEvent(
      new PointerEvent(type, { pointerType: 'mouse' }),
    )
  })
}

const enter = () => {
  pointer('pointerenter')
}
const leave = () => {
  pointer('pointerleave')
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
    document.activeElement?.dispatchEvent(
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
  enter()
  const over = state()
  leave()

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
  enter()
  shortcut()
  shortcut()
  enter()
  const resting = state().shown
  leave()
  enter()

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

it('keeps a focused portal row and closes from it with Escape', () => {
  render()
  run(() => {
    reply().focus()
  })
  enter()
  run(() => {
    element('[aria-label="Portal row"]').focus()
  })
  leave()
  const left = state().shown
  escape()

  const snapshot = () => ({ left, closed: state() })
  expect(snapshot()).toEqual({
    left: true,
    closed: { shown: false, focused: 'reply' },
  })
})

it('keeps the focus in the column when the focused row is removed', () => {
  render()
  shortcut()
  run(() => {
    element('[aria-label="Row"]').focus()
  })
  render({ withRow: false })
  act(() => {
    vi.runAllTimers()
  })

  expect(state()).toEqual({ shown: true, focused: 'column' })
})

function outside(type: 'pointerover' | 'pointerdown') {
  run(() => {
    document.body.dispatchEvent(
      new PointerEvent(type, { bubbles: true, pointerType: 'mouse' }),
    )
  })
}

it('closes on a press outside when no focusout told that the focus left', () => {
  render()
  shortcut()
  run(() => {
    const column = element('.session-info')
    column.addEventListener('focusout', (event) => {
      event.stopPropagation()
    })
    column.blur()
  })
  const before = state().shown
  outside('pointerdown')

  const snapshot = () => ({ before, after: state().shown })
  expect(snapshot()).toEqual({ before: true, after: false })
})

it('closes when the pointer shows up outside without having left', () => {
  render()
  enter()
  const before = state().shown
  outside('pointerover')

  const snapshot = () => ({ before, after: state().shown })
  expect(snapshot()).toEqual({ before: true, after: false })
})

it('stays open when the focused button gets disabled', () => {
  render()
  shortcut()
  run(() => {
    const row = element('[aria-label="Row"]')
    row.focus()
    row.setAttribute('disabled', '')
    row.blur()
  })

  expect(state().shown).toBe(true)
})

it('stays shown while a confirmation from it is open', () => {
  render()
  enter()
  render({ confirming: true })
  leave()
  const confirming = state().shown
  render()

  const snapshot = () => ({ confirming, closed: state().shown })
  expect(snapshot()).toEqual({
    confirming: true,
    closed: false,
  })
})
