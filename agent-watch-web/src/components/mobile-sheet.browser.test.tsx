import '#index.css'

import { act, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { page, userEvent } from 'vitest/browser'

import { MobileSheet } from '#components/mobile-sheet'

let container: HTMLDivElement
let root: Root | null = null

function SheetHarness({
  onClose,
  presentation,
  canDismiss,
}: {
  onClose: () => void
  presentation?: 'bottom' | 'fullscreen'
  canDismiss?: boolean
}) {
  const [open, setOpen] = useState(false)

  return (
    <>
      <button
        aria-label="Open sheet"
        type="button"
        onClick={() => {
          setOpen(true)
        }}
      >
        Open
      </button>
      {open ? (
        <MobileSheet
          {...(canDismiss === undefined ? {} : { canDismiss })}
          label="Example sheet"
          onClose={() => {
            onClose()
            setOpen(false)
          }}
          {...(presentation === undefined ? {} : { presentation })}
        >
          <button type="button">Inside action</button>
        </MobileSheet>
      ) : null}
    </>
  )
}

async function openSheet(props: {
  onClose: () => void
  presentation?: 'bottom' | 'fullscreen'
  canDismiss?: boolean
}) {
  root = createRoot(container)
  act(() => {
    root?.render(<SheetHarness {...props} />)
  })
  const opener = container.querySelector<HTMLButtonElement>(
    '[aria-label="Open sheet"]',
  )
  if (opener === null) throw new Error('The sheet opener is missing')
  await act(async () => {
    await userEvent.click(opener)
  })
  return opener
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  document.documentElement.style.removeProperty('--mobile-viewport-top')
  document.documentElement.style.removeProperty('--mobile-viewport-height')
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

it.each([
  { name: 'while composing', init: { isComposing: true } },
  { name: 'that confirms a composition', init: { keyCode: 229 } },
])('stays open on an Escape $name', async ({ init }) => {
  const onClose = vi.fn()
  await openSheet({ onClose })

  act(() => {
    document.activeElement?.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, ...init }),
    )
  })

  expect(onClose.mock.calls).toEqual([])
})

it('traps focus in a dialog and restores it after Escape closes the sheet', async () => {
  const onClose = vi.fn()
  const opener = await openSheet({ onClose })
  const dialog = container.querySelector<HTMLElement>('[role="dialog"]')
  const insideAction = container.querySelector<HTMLButtonElement>(
    'button:not([aria-label])',
  )

  const openSnapshot = () => ({
    label: dialog?.getAttribute('aria-label') ?? null,
    modal: dialog?.getAttribute('aria-modal') ?? null,
    role: dialog?.getAttribute('role') ?? null,
    focusIsInside: dialog?.contains(document.activeElement) ?? false,
  })
  expect(openSnapshot()).toEqual({
    label: 'Example sheet',
    modal: 'true',
    role: 'dialog',
    focusIsInside: true,
  })

  if (insideAction === null) throw new Error('The sheet action is missing')
  await act(async () => {
    insideAction.focus()
    await userEvent.keyboard('{Escape}')
  })

  const closedSnapshot = () => ({
    closeCalls: onClose.mock.calls,
    dialogIsOpen: container.querySelector('[role="dialog"]') !== null,
    focusReturnedToOpener: document.activeElement === opener,
  })
  expect(closedSnapshot()).toEqual({
    closeCalls: [[]],
    dialogIsOpen: false,
    focusReturnedToOpener: true,
  })
})

it('closes on backdrop clicks without closing when content is clicked', async () => {
  const onClose = vi.fn()
  await openSheet({ onClose })
  const insideAction = container.querySelector<HTMLButtonElement>(
    'button:not([aria-label])',
  )
  const overlay = container.querySelector<HTMLElement>('.mobile-sheet-overlay')
  if (insideAction === null || overlay === null) {
    throw new Error('The sheet controls are missing')
  }
  const snapshot = () => ({
    closeCalls: onClose.mock.calls,
    dialogIsOpen: container.querySelector('[role="dialog"]') !== null,
  })

  await act(async () => {
    await userEvent.click(insideAction)
  })

  expect(snapshot()).toEqual({
    closeCalls: [],
    dialogIsOpen: true,
  })

  await act(async () => {
    await userEvent.click(overlay)
  })

  expect(snapshot()).toEqual({
    closeCalls: [[]],
    dialogIsOpen: false,
  })
})

it('closes when a pointerdown lands outside the overlay', async () => {
  const onClose = vi.fn()
  await openSheet({ onClose })
  const outside = document.createElement('button')
  outside.type = 'button'
  container.append(outside)

  act(() => {
    outside.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }))
  })

  const snapshot = () => ({
    closeCalls: onClose.mock.calls,
    dialogIsOpen: container.querySelector('[role="dialog"]') !== null,
  })
  expect(snapshot()).toEqual({
    closeCalls: [[]],
    dialogIsOpen: false,
  })
})

it.each([
  { layer: 'a toast', className: 'async-action-toast-stack' },
  {
    layer: 'the Activity backdrop',
    className: 'async-action-activity-backdrop',
  },
])('stays open when $layer over it is pressed', async ({ className }) => {
  const onClose = vi.fn()
  await openSheet({ onClose })
  const overlay = document.createElement('div')
  overlay.className = className
  const target = document.createElement('button')
  target.type = 'button'
  overlay.append(target)
  container.append(overlay)

  act(() => {
    target.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }))
  })

  const snapshot = () => ({
    closeCalls: onClose.mock.calls,
    dialogIsOpen: container.querySelector('[role="dialog"]') !== null,
  })
  expect(snapshot()).toEqual({ closeCalls: [], dialogIsOpen: true })
})

function NestedSheets() {
  const [innerOpen, setInnerOpen] = useState(false)
  const [outerOpen, setOuterOpen] = useState(true)

  return outerOpen ? (
    <MobileSheet
      label="Outer sheet"
      onClose={() => {
        setOuterOpen(false)
      }}
    >
      <button
        type="button"
        onClick={() => {
          setInnerOpen(true)
        }}
      >
        Open inner sheet
      </button>
      {innerOpen ? (
        <MobileSheet
          label="Inner sheet"
          onClose={() => {
            setInnerOpen(false)
          }}
          portal
        >
          <button type="button">Inner action</button>
        </MobileSheet>
      ) : null}
    </MobileSheet>
  ) : null
}

it('stays open under a sheet opened from it', async () => {
  root = createRoot(container)
  act(() => {
    root?.render(<NestedSheets />)
  })
  const openSheets = () =>
    [...document.querySelectorAll('[role="dialog"]')].map((sheet) =>
      sheet.getAttribute('aria-label'),
    )

  await act(async () => {
    await userEvent.click(
      page.getByRole('button', { name: 'Open inner sheet' }),
    )
  })
  await act(async () => {
    await userEvent.click(page.getByRole('button', { name: 'Inner action' }))
  })
  expect(openSheets()).toEqual(['Outer sheet', 'Inner sheet'])

  await act(async () => {
    await userEvent.keyboard('{Escape}')
  })
  expect(openSheets()).toEqual(['Outer sheet'])
})

// Keeps its own open state, so that opening the second sheet does not re-render
// the first one, which would reorder their key listeners.
function SecondSheetOpener() {
  const [open, setOpen] = useState(false)

  return (
    <>
      <button
        type="button"
        onClick={() => {
          setOpen(true)
        }}
      >
        Open another
      </button>
      {open ? (
        <MobileSheet
          label="Second sheet"
          onClose={() => {
            setOpen(false)
          }}
          portal
        >
          <button type="button">Second action</button>
        </MobileSheet>
      ) : null}
    </>
  )
}

it('closes only the sheet opened from another one with Escape', async () => {
  const onFirstClose = vi.fn()
  root = createRoot(container)
  act(() => {
    root?.render(
      <MobileSheet label="First sheet" onClose={onFirstClose}>
        <SecondSheetOpener />
      </MobileSheet>,
    )
  })
  const opener = container.querySelector<HTMLButtonElement>('button')
  if (opener === null) throw new Error('The second sheet opener is missing')
  await act(async () => {
    await userEvent.click(opener)
  })
  await act(async () => {
    await userEvent.keyboard('{Escape}')
  })

  const snapshot = () => ({
    firstCloseCalls: onFirstClose.mock.calls,
    dialogs: Array.from(
      document.querySelectorAll('[role="dialog"]'),
      (dialog) => dialog.getAttribute('aria-label'),
    ),
  })
  expect(snapshot()).toEqual({
    firstCloseCalls: [],
    dialogs: ['First sheet'],
  })
})

it('keeps a non-dismissible full-screen sheet open', async () => {
  const onClose = vi.fn()
  await openSheet({
    canDismiss: false,
    onClose,
    presentation: 'fullscreen',
  })
  const overlay = container.querySelector<HTMLElement>('.mobile-sheet-overlay')

  if (overlay === null) throw new Error('The sheet overlay is missing')
  await act(async () => {
    await userEvent.click(overlay)
    await userEvent.keyboard('{Escape}')
  })

  const dialog = container.querySelector<HTMLElement>('[role="dialog"]')
  const snapshot = () => ({
    closeCalls: onClose.mock.calls,
    dialogClass: dialog?.className ?? null,
    presentation: overlay.getAttribute('data-presentation'),
  })
  expect(snapshot()).toEqual({
    closeCalls: [],
    dialogClass: 'mobile-sheet mobile-sheet--fullscreen',
    presentation: 'fullscreen',
  })
})

it('fits a full-screen sheet to the visual viewport', async () => {
  document.documentElement.style.setProperty('--mobile-viewport-top', '40px')
  document.documentElement.style.setProperty(
    '--mobile-viewport-height',
    '320px',
  )
  await openSheet({ onClose: vi.fn(), presentation: 'fullscreen' })
  const overlay = container.querySelector<HTMLElement>('.mobile-sheet-overlay')
  const sheet = container.querySelector<HTMLElement>('.mobile-sheet')
  if (overlay === null || sheet === null) {
    throw new Error('The full-screen sheet is missing')
  }

  const snapshot = () => ({
    overlayTop: overlay.getBoundingClientRect().top,
    overlayHeight: overlay.getBoundingClientRect().height,
    sheetTop: sheet.getBoundingClientRect().top,
    sheetBottom: sheet.getBoundingClientRect().bottom,
  })
  expect(snapshot()).toEqual({
    overlayTop: 40,
    overlayHeight: 320,
    sheetTop: 40,
    sheetBottom: 360,
  })
})
