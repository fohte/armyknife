import { act, type ComponentProps } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { CommandPalette } from '#components/command-palette'
import type { Session } from '#types'

let container: HTMLDivElement
let root: Root | null = null

const session: Session = {
  id: 'session-kite',
  category: 'needs_action',
  isPaused: false,
  kind: 'Question',
  title: 'Pick a color for the kite',
  preview: null,
  elapsedSeconds: 300,
  unread: true,
  task: {
    id: 'task-kite',
    number: 2048,
    title: 'Build a kite',
    priority: 1,
  },
  repo: 'example/garden',
  branch: 'feature/kite',
  canOpenInTerminal: true,
  project: 'kite festival',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}

function handlers() {
  return {
    onClose: vi.fn(),
    onOpenSession: vi.fn<(id: string) => void>(),
    onLater: vi.fn<(id: string) => void>(),
    onRunCommand: vi.fn(),
  }
}

function renderPalette(
  props: Partial<ComponentProps<typeof CommandPalette>> = {},
) {
  root ??= createRoot(container)
  act(() => {
    root?.render(
      <CommandPalette
        mobile
        sessions={[session]}
        recentSessionIds={[]}
        onClose={() => undefined}
        onCloseSession={() => undefined}
        onRestartSession={() => undefined}
        onOpenSession={() => undefined}
        onOpenSessionBeside={() => undefined}
        onLater={() => undefined}
        onOpenInTerminal={() => undefined}
        onRunCommand={() => undefined}
        {...props}
      />,
    )
  })
}

function row(title: string) {
  const found = Array.from(
    container.querySelectorAll<HTMLElement>('[role="option"]'),
  ).find(
    (element) =>
      element.querySelector('.session-title, strong')?.textContent === title,
  )
  if (found === undefined) throw new Error(`Missing row: ${title}`)
  return found
}

function pointer(
  target: HTMLElement,
  type: string,
  init: PointerEventInit = {},
) {
  act(() => {
    target.dispatchEvent(
      new PointerEvent(type, {
        bubbles: true,
        cancelable: true,
        pointerId: 1,
        pointerType: 'touch',
        isPrimary: true,
        clientX: 100,
        clientY: 100,
        ...init,
      }),
    )
  })
}

function hold(title: string, during: (target: HTMLElement) => void = () => {}) {
  const target = row(title)
  vi.useFakeTimers()
  pointer(target, 'pointerdown')
  during(target)
  act(() => {
    vi.advanceTimersByTime(500)
  })
  vi.useRealTimers()
}

// The release of a finger, which the browser may follow with a click.
function release(title: string) {
  const target = row(title)
  pointer(target, 'pointerup')
  act(() => {
    target.click()
  })
}

function sheet() {
  const dialog = container.querySelector('.command-palette-actions-sheet')
  if (dialog === null) return null
  return {
    label: dialog.getAttribute('aria-label'),
    target: dialog.querySelector('.command-palette-actions-sheet-target')
      ?.textContent,
    actions: Array.from(
      dialog.querySelectorAll('[role="menuitem"]'),
      (item) => item.textContent,
    ),
  }
}

function paletteState() {
  return {
    value: container.querySelector<HTMLInputElement>(
      '.command-palette-search input',
    )?.value,
    scope: container.querySelector('[role="tab"][aria-selected="true"]')
      ?.textContent,
    chip:
      container.querySelector('.command-palette-chip-label')?.textContent ??
      null,
    selected: container.querySelector(
      '[role="option"][aria-selected="true"] :is(.session-title, strong)',
    )?.textContent,
    hints: Array.from(
      container.querySelectorAll('.command-palette-hints > span'),
      (hint) => hint.textContent,
    ),
    menuOpen: container.querySelector('.command-palette-actions') !== null,
  }
}

function calls(mocks: ReturnType<typeof handlers>) {
  return {
    close: mocks.onClose.mock.calls,
    openSession: mocks.onOpenSession.mock.calls,
    later: mocks.onLater.mock.calls,
    runCommand: mocks.onRunCommand.mock.calls,
  }
}

const noCalls = { close: [], openSession: [], later: [], runCommand: [] }

const sessionSheet = {
  label: 'Session actions',
  target: 'Pick a color for the kite',
  actions: [
    'Open session',
    'Open beside',
    'Later',
    'Copy session ID',
    'Open in terminal',
    'Close this session',
  ],
}

async function choose(label: string) {
  const button = Array.from(
    container.querySelectorAll<HTMLButtonElement>(
      '.command-palette-actions-sheet button',
    ),
  ).find((element) => element.textContent === label)
  if (button === undefined) throw new Error(`Missing button: ${label}`)
  await act(async () => {
    await userEvent.click(button)
  })
}

async function pressKeys(...keys: string[]) {
  for (const key of keys) {
    await act(async () => {
      await userEvent.keyboard(key)
    })
  }
}

function stubActions(restart: boolean) {
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>(() =>
      Promise.resolve(
        new Response(
          JSON.stringify({
            message: true,
            answerQuestion: false,
            interrupt: false,
            openInTerminal: true,
            rewind: false,
            restart,
          }),
          { headers: { 'content-type': 'application/json' } },
        ),
      ),
    ),
  )
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  stubActions(false)
  container = document.createElement('div')
  document.body.append(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.useRealTimers()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

it.each([
  ['session', '', sessionSheet.target, sessionSheet],
  [
    'task',
    '#kite',
    'tq-2048 Build a kite',
    {
      label: 'Task actions',
      target: 'tq-2048 Build a kite',
      actions: ['Show sessions', 'Open in tq'],
    },
  ],
  [
    'project',
    '@kite',
    'kite festival',
    {
      label: 'Project actions',
      target: 'kite festival',
      actions: ['Show sessions'],
    },
  ],
  [
    'command',
    '>Close all done',
    'Close all done',
    {
      label: 'Command actions',
      target: 'Close all done',
      actions: ['Run command'],
    },
  ],
])(
  'opens the sheet of a %s row with a long press, without choosing the row',
  (_type, initialQuery, title, expected) => {
    const mocks = handlers()
    renderPalette({ initialQuery, ...mocks })
    const before = paletteState()

    hold(title)
    release(title)

    const snapshot = () => ({
      sheet: sheet(),
      palette: paletteState(),
      calls: calls(mocks),
    })
    expect(snapshot()).toEqual({
      sheet: expected,
      palette: { ...before, selected: title },
      calls: noCalls,
    })
  },
)

it('highlights the pressed row and keeps the hints of the selected one', () => {
  renderPalette()
  const before = paletteState()

  hold('New session')

  expect(paletteState()).toEqual({ ...before, selected: 'New session' })
})

it('opens the sheet on a row of the sessions of a picked task', () => {
  renderPalette({ initialPickedItemId: 'task:task-kite' })

  hold(sessionSheet.target)

  expect(sheet()).toEqual(sessionSheet)
})

it('opens the sheet with a contextmenu', () => {
  renderPalette()

  const contextMenu = new MouseEvent('contextmenu', {
    bubbles: true,
    cancelable: true,
  })

  act(() => {
    row(sessionSheet.target).dispatchEvent(contextMenu)
  })

  const snapshot = () => ({
    sheet: sheet(),
    prevented: contextMenu.defaultPrevented,
  })
  expect(snapshot()).toEqual({ sheet: sessionSheet, prevented: true })
})

it.each<[string, (target: HTMLElement) => void]>([
  [
    'the finger moves sideways',
    (target) => {
      pointer(target, 'pointermove', { clientX: 120 })
    },
  ],
  [
    'the finger scrolls the list',
    (target) => {
      pointer(target, 'pointermove', { clientY: 130 })
    },
  ],
  [
    'the browser takes over the pointer',
    (target) => {
      pointer(target, 'pointercancel')
    },
  ],
  [
    'a second finger touches the row',
    (target) => {
      pointer(target, 'pointerdown', { pointerId: 2, isPrimary: false })
    },
  ],
])('does not open the sheet when %s', (_name, interrupt) => {
  renderPalette()

  hold(sessionSheet.target, interrupt)

  expect(sheet()).toEqual(null)
})

it('does not choose the row on the release after a second finger touched it', () => {
  const mocks = handlers()
  renderPalette(mocks)

  hold(sessionSheet.target, (target) => {
    pointer(target, 'pointerdown', { pointerId: 2, isPrimary: false })
  })
  release(sessionSheet.target)

  expect(calls(mocks)).toEqual(noCalls)
})

it('takes the press after a long press that ended without a click', async () => {
  const mocks = handlers()
  renderPalette(mocks)
  hold(sessionSheet.target)
  await choose('Cancel')

  pointer(row(sessionSheet.target), 'pointerdown')
  release(sessionSheet.target)

  expect(calls(mocks)).toEqual({
    ...noCalls,
    openSession: [['session-kite']],
  })
})

it('disables the terminal action of the sheet while the terminal opens', () => {
  renderPalette({ pendingFocusSessionId: session.id })

  hold(sessionSheet.target)

  expect(
    Array.from(
      container.querySelectorAll(
        '.command-palette-actions-sheet [role="menuitem"]:disabled',
      ),
      (item) => item.textContent,
    ),
  ).toEqual(['Opening terminal…'])
})

it('opens the session with a short press', () => {
  const mocks = handlers()
  renderPalette(mocks)

  vi.useFakeTimers()
  pointer(row(sessionSheet.target), 'pointerdown')
  release(sessionSheet.target)
  act(() => {
    vi.advanceTimersByTime(500)
  })

  const snapshot = () => ({ sheet: sheet(), calls: calls(mocks) })
  expect(snapshot()).toEqual({
    sheet: null,
    calls: { ...noCalls, openSession: [['session-kite']] },
  })
})

it('leaves a long press and a contextmenu to the browser on a desktop', () => {
  renderPalette({ mobile: false })
  const contextMenu = new MouseEvent('contextmenu', {
    bubbles: true,
    cancelable: true,
  })

  hold(sessionSheet.target)
  act(() => {
    row(sessionSheet.target).dispatchEvent(contextMenu)
  })

  const snapshot = () => ({
    sheet: sheet(),
    prevented: contextMenu.defaultPrevented,
  })
  expect(snapshot()).toEqual({
    sheet: null,
    prevented: false,
  })
})

const pickedTaskSheet = {
  props: { initialPickedItemId: 'task:task-kite' },
  title: sessionSheet.target,
}

const taskSheet = {
  props: { initialQuery: '#kite' },
  title: 'tq-2048 Build a kite',
}

it.each([
  ['Cancel', taskSheet, () => choose('Cancel')],
  ['Escape', taskSheet, () => pressKeys('{Escape}')],
  ['Cancel over a picked task', pickedTaskSheet, () => choose('Cancel')],
  [
    'a press outside it',
    taskSheet,
    async () => {
      const overlay = container.querySelector('.mobile-sheet-overlay')
      if (overlay === null) throw new Error('Sheet was not rendered')
      await act(async () => {
        await userEvent.click(overlay, { position: { x: 5, y: 5 } })
      })
    },
  ],
])(
  'closes only the sheet with %s',
  async (_name, { props, title }, dismiss) => {
    const mocks = handlers()
    renderPalette({ ...props, ...mocks })
    const before = paletteState()
    hold(title)

    await dismiss()

    const snapshot = () => ({
      sheet: sheet(),
      palette: paletteState(),
      calls: calls(mocks),
    })
    expect(snapshot()).toEqual({ sheet: null, palette: before, calls: noCalls })
  },
)

it('does not move the list or the scope with keys while the sheet is open', async () => {
  renderPalette()
  hold(sessionSheet.target)
  const before = paletteState()

  await pressKeys('{ArrowDown}', '{ArrowRight}', '{Tab}')

  const snapshot = () => ({ sheet: sheet(), palette: paletteState() })
  expect(snapshot()).toEqual({
    sheet: sessionSheet,
    palette: before,
  })
})

it('runs an action of the sheet as the actions menu does', async () => {
  const mocks = handlers()
  renderPalette(mocks)
  hold(sessionSheet.target)

  await choose('Later')

  const snapshot = () => ({ sheet: sheet(), calls: calls(mocks) })
  expect(snapshot()).toEqual({
    sheet: null,
    calls: { ...noCalls, later: [['session-kite']] },
  })
})

it('keeps the sheet open and says the session ID was copied', async () => {
  vi.spyOn(navigator.clipboard, 'writeText').mockResolvedValue()
  renderPalette()
  hold(sessionSheet.target)

  await choose('Copy session ID')

  expect(sheet()).toEqual({
    ...sessionSheet,
    actions: sessionSheet.actions.map((action) =>
      action === 'Copy session ID' ? 'Copied' : action,
    ),
  })
})

it('replaces the sheet with the restart confirmation', async () => {
  stubActions(true)
  renderPalette()
  hold(sessionSheet.target)
  await vi.waitFor(() => {
    if (sheet()?.actions.includes('Restart session') !== true) {
      throw new Error('Restart was not offered')
    }
  })

  await choose('Restart session')

  const snapshot = () => ({
    sheet: sheet(),
    confirmation:
      document.body.querySelector('.restart-session-confirmation') !== null,
  })
  expect(snapshot()).toEqual({ sheet: null, confirmation: true })
})

it('focuses the sheet itself when it is open from the start', () => {
  renderPalette({ initialSheetItemId: session.id })

  expect(document.activeElement).toBe(
    container.querySelector('.command-palette-actions-sheet'),
  )
})

it('copies the session ID from the sheet without a clipboard API', async () => {
  vi.stubGlobal('navigator', { platform: 'Linux x86_64' })
  const copied: Array<string | null> = []
  // execCommand copies the selection, which is gone once the focus moved.
  vi.spyOn(document, 'execCommand').mockImplementation(() => {
    const focused = document.activeElement
    copied.push(focused instanceof HTMLTextAreaElement ? focused.value : null)
    return true
  })
  renderPalette()
  hold(sessionSheet.target)

  await choose('Copy session ID')

  expect(copied).toEqual(['session-kite'])
})
