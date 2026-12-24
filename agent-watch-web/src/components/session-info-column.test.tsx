import '#components/session-view-panel-stack.css'

import { act, useState } from 'react'
import { createPortal } from 'react-dom'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { page } from 'vitest/browser'

import { SessionInfoColumn } from '#components/session-info-column'
import { useSessionInfoLayout } from '#session-info-layout'

function Row() {
  const [expanded, setExpanded] = useState(false)
  return (
    <button
      type="button"
      aria-label="Row"
      aria-expanded={expanded}
      onClick={() => {
        setExpanded(true)
      }}
    >
      Row
    </button>
  )
}

function ColumnHarness({
  confirming,
  withRow,
}: {
  confirming: boolean
  withRow: boolean
}) {
  const [open, setOpen] = useState(false)
  const [portalTarget, setPortalTarget] = useState<HTMLDivElement | null>(null)
  const layout = useSessionInfoLayout()
  const toggle = () => {
    setOpen((current) => !current)
  }
  return (
    <>
      <textarea aria-label="Reply" />
      <div className="session-view-panel-stack-row" style={{ width: 1000 }}>
        <div className="session-view-panel-stack-body">
          <div
            className="conversation-scroll"
            style={{ width: '100%', height: 300, overflowY: 'auto' }}
          >
            {Array.from({ length: 30 }, (_, index) => (
              <p key={index} data-paragraph={index}>
                {'Retry the request after a short delay. '.repeat(8)}
              </p>
            ))}
          </div>
        </div>
        <div className="session-view-panel-stack-aside">
          <SessionInfoColumn
            groups={[]}
            open={open}
            confirming={confirming}
            layout={layout}
            onToggle={toggle}
          >
            <aside className="session-info" tabIndex={-1}>
              {withRow ? <Row /> : null}
              <div ref={setPortalTarget} />
            </aside>
          </SessionInfoColumn>
        </div>
      </div>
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

beforeEach(async () => {
  window.localStorage.clear()
  await page.viewport(1280, 800)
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
  vi.restoreAllMocks()
  window.localStorage.clear()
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
    shown:
      container.querySelector('.session-info-overlay:not([hidden])') !== null,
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

const press = (selector: string) => {
  run(() => {
    element(selector).click()
  })
}
const pressLine = () => {
  press('.session-info-edge')
}

function key(name: string, shiftKey = false) {
  const event = new KeyboardEvent('keydown', {
    key: name,
    shiftKey,
    bubbles: true,
    cancelable: true,
  })
  run(() => {
    element('.session-info-edge').dispatchEvent(event)
  })
  return event
}

function drag(distance: number) {
  const edge = element('.session-info-edge')
  vi.spyOn(edge, 'setPointerCapture').mockImplementation(() => undefined)
  const send = (type: string, clientX: number) => {
    run(() => {
      edge.dispatchEvent(
        new PointerEvent(type, { pointerId: 1, clientX, bubbles: true }),
      )
    })
  }
  send('pointerdown', 500)
  send('pointermove', 500 - distance)
  send('pointerup', 500 - distance)
  // A browser fires a click on the captured element after a drag.
  pressLine()
}

async function resizeWindow(width: number) {
  vi.useRealTimers()
  await act(async () => {
    await page.viewport(width, 800)
    await new Promise((resolve) => requestAnimationFrame(resolve))
    await new Promise((resolve) => requestAnimationFrame(resolve))
  })
  vi.useFakeTimers()
}

const columnWidth = () =>
  element('.session-info-overlay').getBoundingClientRect().width

function pin() {
  const line = container.querySelector('.session-info-edge')
  const shown = state().shown
  return {
    shown,
    dots: container.querySelector('.session-info-dots') !== null,
    docked:
      container.querySelector('.session-info-overlay[data-docked]') !== null,
    name: shown ? line?.getAttribute('aria-label') : null,
    pressed: shown ? line?.getAttribute('aria-pressed') : null,
    saved: window.localStorage.getItem('agent-watch:session-info-pinned'),
  }
}

it('pins from the line and returns to the dots from the same line', () => {
  render()
  enter()
  press('[aria-label="Row"]')
  const over = pin()
  pressLine()
  leave()
  const pinned = pin()
  enter()
  pressLine()
  const unpinned = pin()
  leave()
  enter()

  const snapshot = () => ({
    over,
    pinned,
    unpinned,
    returned: pin(),
    row: element('[aria-label="Row"]').getAttribute('aria-expanded'),
  })
  const overlaid = {
    shown: true,
    dots: true,
    docked: false,
    name: 'Keep session info open',
    pressed: 'false',
  }
  expect(snapshot()).toEqual({
    over: { ...overlaid, saved: null },
    pinned: {
      shown: true,
      dots: false,
      docked: true,
      name: 'Hide session info',
      pressed: 'true',
      saved: 'true',
    },
    unpinned: {
      shown: false,
      dots: true,
      docked: false,
      name: null,
      pressed: null,
      saved: 'false',
    },
    returned: { ...overlaid, saved: 'false' },
    row: 'true',
  })
})

it('keeps a pinned column through Escape, leaving and pressing outside', () => {
  window.localStorage.setItem('agent-watch:session-info-pinned', 'true')
  render()
  run(() => {
    element('[aria-label="Row"]').focus()
  })
  const pressed = new KeyboardEvent('keydown', {
    key: 'Escape',
    bubbles: true,
    cancelable: true,
  })
  run(() => {
    element('[aria-label="Row"]').dispatchEvent(pressed)
  })
  enter()
  leave()
  outside('pointerdown')
  run(() => {
    reply().focus()
  })

  const snapshot = () => ({
    claimedEscape: pressed.defaultPrevented,
    ...state(),
  })
  expect(snapshot()).toEqual({
    claimedEscape: false,
    shown: true,
    focused: 'reply',
  })
})

it('resizes by a drag without pinning, and keeps the width when pinned', () => {
  render()
  enter()
  drag(60)
  const dragged = { width: columnWidth(), docked: pin().docked }
  pressLine()

  const snapshot = () => ({
    dragged,
    pinned: { width: columnWidth(), docked: pin().docked },
    saved: window.localStorage.getItem('agent-watch:session-info-width'),
  })
  expect(snapshot()).toEqual({
    dragged: { width: 400, docked: false },
    pinned: { width: 400, docked: true },
    saved: '400',
  })
})

it('does not count a press that barely moves as a drag', () => {
  render()
  enter()
  drag(1)

  const snapshot = () => ({ width: columnWidth(), docked: pin().docked })
  expect(snapshot()).toEqual({ width: 340, docked: true })
})

it.each([
  { name: 'over the conversation', pinned: 'false', widest: 1000 },
  { name: 'beside the conversation', pinned: 'true', widest: 520 },
])(
  'resizes the column $name within its limits by the arrow keys',
  ({ pinned, widest }) => {
    window.localStorage.setItem('agent-watch:session-info-pinned', pinned)
    render()
    enter()
    const after = (name: string, shiftKey = false, times = 1) => {
      for (let index = 0; index < times; index += 1) key(name, shiftKey)
      return columnWidth()
    }

    const snapshot = () => ({
      wider: after('ArrowLeft'),
      muchWider: after('ArrowLeft', true),
      narrower: after('ArrowRight'),
      widest: after('ArrowLeft', true, 20),
      narrowest: after('ArrowRight', true, 20),
    })
    expect(snapshot()).toEqual({
      wider: 350,
      muchWider: 390,
      narrower: 380,
      widest,
      narrowest: 280,
    })
  },
)

it('fits a saved width that is too wide without saving the fitted one', () => {
  window.localStorage.setItem('agent-watch:session-info-pinned', 'true')
  window.localStorage.setItem('agent-watch:session-info-width', '900')
  render()
  key('ArrowLeft')

  const snapshot = () => ({
    width: columnWidth(),
    saved: window.localStorage.getItem('agent-watch:session-info-width'),
  })
  expect(snapshot()).toEqual({ width: 520, saved: '900' })
})

it('only resizes from the line in a window narrower than 1200px', async () => {
  window.localStorage.setItem('agent-watch:session-info-pinned', 'true')
  await resizeWindow(1199)
  render()
  const narrow = pin()
  enter()
  pressLine()
  const pressed = pin()
  run(() => {
    element('.session-info-edge').dispatchEvent(
      new PointerEvent('pointerover', { bubbles: true, pointerType: 'mouse' }),
    )
  })
  const guide = element('[role="tooltip"]').textContent
  await resizeWindow(1200)

  const snapshot = () => ({ narrow, pressed, guide, widened: pin() })
  expect(snapshot()).toEqual({
    narrow: {
      shown: false,
      dots: true,
      docked: false,
      name: null,
      pressed: null,
      saved: 'true',
    },
    pressed: {
      shown: true,
      dots: true,
      docked: false,
      name: 'Resize session info',
      pressed: null,
      saved: 'true',
    },
    guide: 'Drag to resize',
    widened: {
      shown: true,
      dots: false,
      docked: true,
      name: 'Hide session info',
      pressed: 'true',
      saved: 'true',
    },
  })
})

it.each([
  { pinned: 'false', guide: 'Click to keep open · Drag to resize' },
  { pinned: 'true', guide: 'Click to hide · Drag to resize' },
])('guides the line when pinned is $pinned', ({ pinned, guide }) => {
  window.localStorage.setItem('agent-watch:session-info-pinned', pinned)
  render()
  enter()
  run(() => {
    element('.session-info-edge').dispatchEvent(
      new PointerEvent('pointerover', { bubbles: true, pointerType: 'mouse' }),
    )
  })

  expect(element('[role="tooltip"]').textContent).toBe(guide)
})

it.each([
  { name: 'a paragraph in the middle', paragraph: 12 },
  { name: 'the bottom', paragraph: null },
])('keeps $name in view while pinning', ({ paragraph }) => {
  render()
  const conversation = element('.conversation-scroll')
  const top = () =>
    paragraph === null
      ? conversation.scrollHeight -
        conversation.scrollTop -
        conversation.clientHeight
      : Math.round(
          element(
            `[data-paragraph="${String(paragraph)}"]`,
          ).getBoundingClientRect().top -
            conversation.getBoundingClientRect().top,
        )
  conversation.scrollTop =
    paragraph === null
      ? conversation.scrollHeight
      : element(`[data-paragraph="${String(paragraph)}"]`).offsetTop -
        conversation.offsetTop
  const before = top()
  enter()
  pressLine()

  const snapshot = () => ({ docked: pin().docked, position: top() })
  expect(snapshot()).toEqual({ docked: true, position: before })
})

it('pins while the storage refuses to save', () => {
  const refusing = vi
    .spyOn(Storage.prototype, 'setItem')
    .mockImplementation(() => {
      throw new DOMException('Quota exceeded', 'QuotaExceededError')
    })
  render()
  enter()
  pressLine()
  const docked = pin().docked
  // A save that works again drops the value held in memory.
  refusing.mockRestore()
  pressLine()

  const snapshot = () => ({ docked, unpinned: pin() })
  expect(snapshot()).toEqual({
    docked: true,
    unpinned: {
      shown: false,
      dots: true,
      docked: false,
      name: null,
      pressed: null,
      saved: 'false',
    },
  })
})

it('returns the focus when a column holding it is unpinned', () => {
  render()
  run(() => {
    reply().focus()
  })
  shortcut()
  pressLine()
  pressLine()

  const snapshot = () => ({ ...state(), docked: pin().docked })
  expect(snapshot()).toEqual({ shown: false, focused: 'reply', docked: false })
})

it('keeps the column under a drag that leaves it', () => {
  render()
  enter()
  const edge = element('.session-info-edge')
  vi.spyOn(edge, 'setPointerCapture').mockImplementation(() => undefined)
  const send = (type: string) => {
    run(() => {
      edge.dispatchEvent(
        new PointerEvent(type, { pointerId: 1, clientX: 500, bubbles: true }),
      )
    })
  }
  send('pointerdown')
  leave()
  const dragging = state().shown
  send('pointerup')

  const snapshot = () => ({ dragging, released: state().shown })
  expect(snapshot()).toEqual({ dragging: true, released: false })
})
