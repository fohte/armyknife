import { act, type ComponentProps } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { MessageActions } from '#components/message-actions'

let container: HTMLDivElement
let root: Root | null = null
let clipboardDescriptor: PropertyDescriptor | undefined
let execCommandDescriptor: PropertyDescriptor | undefined
let originalUrl = ''

function render(props: Partial<ComponentProps<typeof MessageActions>> = {}) {
  const { children, ...messageProps } = props
  root ??= createRoot(container)
  act(() => {
    root?.render(
      <MessageActions
        isMobile={false}
        messageId="message-fixture"
        sessionId="session-fixture"
        text="Retries now stop after the configured limit."
        menuOpen={false}
        {...messageProps}
      >
        {children ?? <p>Retries now stop after the configured limit.</p>}
      </MessageActions>,
    )
  })
}

async function hoverMessage() {
  const message = container.querySelector<HTMLElement>('.message-actions')
  if (message !== null) await userEvent.hover(message)
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
  originalUrl = `${window.location.pathname}${window.location.search}${window.location.hash}`
  window.history.replaceState({}, '', '/sessions/example?filter=active')
  clipboardDescriptor = Object.getOwnPropertyDescriptor(navigator, 'clipboard')
  execCommandDescriptor = Object.getOwnPropertyDescriptor(
    document,
    'execCommand',
  )
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  if (clipboardDescriptor === undefined) {
    Reflect.deleteProperty(navigator, 'clipboard')
  } else {
    Object.defineProperty(navigator, 'clipboard', clipboardDescriptor)
  }
  clipboardDescriptor = undefined
  if (execCommandDescriptor === undefined) {
    Reflect.deleteProperty(document, 'execCommand')
  } else {
    Object.defineProperty(document, 'execCommand', execCommandDescriptor)
  }
  execCommandDescriptor = undefined
  window.history.replaceState({}, '', originalUrl)
  vi.unstubAllGlobals()
})

it('copies an absolute message link with the current path', async () => {
  const writeText = vi.fn<(text: string) => Promise<void>>(() =>
    Promise.resolve(),
  )
  Object.defineProperty(navigator, 'clipboard', {
    configurable: true,
    value: { writeText },
  })
  render()
  await hoverMessage()

  const button = container.querySelector<HTMLButtonElement>('button')
  if (button !== null) await userEvent.click(button)
  await new Promise((resolve) => setTimeout(resolve, 0))

  const copiedLink = `${window.location.origin}/sessions/example?session=session-fixture&message=message-fixture`
  const actual = `${JSON.stringify(writeText.mock.calls)}\n${container.querySelector('[role="status"]')?.textContent ?? ''}`
  const expected = `${JSON.stringify([[copiedLink]])}\nMessage link copied`
  expect(actual).toEqual(expected)
})

it('copies the original message text', async () => {
  const writeText = vi.fn<(text: string) => Promise<void>>(() =>
    Promise.resolve(),
  )
  Object.defineProperty(navigator, 'clipboard', {
    configurable: true,
    value: { writeText },
  })
  render()
  await hoverMessage()

  const button = container.querySelector<HTMLButtonElement>(
    '[aria-label="Copy text"]',
  )
  if (button !== null) await userEvent.click(button)
  await new Promise((resolve) => setTimeout(resolve, 0))

  const actual = `${JSON.stringify(writeText.mock.calls)}\n${container.querySelector('[role="status"]')?.textContent ?? ''}`
  const expected = `${JSON.stringify([['Retries now stop after the configured limit.']])}\nMessage text copied`
  expect(actual).toEqual(expected)
})

it('restores focus after copying through the execCommand fallback', async () => {
  Object.defineProperty(navigator, 'clipboard', {
    configurable: true,
    value: undefined,
  })
  const execCommand = vi.fn<() => boolean>(() => true)
  Object.defineProperty(document, 'execCommand', {
    configurable: true,
    value: execCommand,
  })
  render({ menuOpen: true })

  const button = container.querySelector<HTMLButtonElement>(
    '[aria-label="Copy text"]',
  )
  act(() => button?.focus())
  await userEvent.keyboard('{Enter}')
  await new Promise((resolve) => setTimeout(resolve, 0))

  const actual = [
    String(execCommand.mock.calls.length > 0),
    String(document.activeElement === button),
    container.querySelector('[role="status"]')?.textContent ?? '',
  ].join('\n')
  expect(actual).toEqual('true\ntrue\nMessage text copied')
})

it('announces when the message text cannot be copied', async () => {
  Object.defineProperty(navigator, 'clipboard', {
    configurable: true,
    value: {
      writeText: () => Promise.reject(new Error('clipboard unavailable')),
    },
  })
  Object.defineProperty(document, 'execCommand', {
    configurable: true,
    value: () => false,
  })
  render({ menuOpen: true })

  const button = container.querySelector<HTMLButtonElement>(
    '[aria-label="Copy text"]',
  )
  if (button !== null) await userEvent.click(button)
  await new Promise((resolve) => setTimeout(resolve, 0))

  expect(container.querySelector('[role="status"]')?.textContent ?? '').toEqual(
    'Could not copy message text',
  )
})

it('omits Copy link when a message has no id', () => {
  render({ menuOpen: true, messageId: undefined })

  expect(
    Array.from(container.querySelectorAll('button')).map(
      (button) => button.getAttribute('aria-label') ?? button.textContent,
    ),
  ).toEqual(['Copy text'])
})

it('reveals desktop copy actions while the pointer is over the message', async () => {
  render()
  const message = container.querySelector<HTMLElement>('.message-actions')
  const toolbar = container.querySelector<HTMLElement>(
    '.message-actions-toolbar',
  )
  const before =
    toolbar === null ? 'missing' : getComputedStyle(toolbar).opacity
  if (message !== null) await userEvent.hover(message)

  expect(
    `${before}\n${toolbar === null ? 'missing' : getComputedStyle(toolbar).opacity}`,
  ).toEqual('0\n1')
})

it('reveals desktop copy actions when a toolbar button receives keyboard focus', () => {
  render()
  const toolbar = container.querySelector<HTMLElement>(
    '.message-actions-toolbar',
  )
  const button = toolbar?.querySelector<HTMLButtonElement>('button')
  act(() => {
    button?.focus()
  })

  const opacity =
    toolbar === null ? 'missing' : getComputedStyle(toolbar).opacity
  const buttonTabIndex = String(button?.tabIndex ?? 'missing')
  expect(`${opacity}\n${buttonTabIndex}`).toEqual('1\n0')
})

it('keeps focus in the toolbar after copying with the keyboard', async () => {
  const writeText = vi.fn<(text: string) => Promise<void>>(() =>
    Promise.resolve(),
  )
  Object.defineProperty(navigator, 'clipboard', {
    configurable: true,
    value: { writeText },
  })
  render()
  const linkButton = container.querySelector<HTMLButtonElement>(
    '.message-actions-toolbar button',
  )
  act(() => {
    linkButton?.focus()
  })

  await userEvent.keyboard('{Enter}')
  await new Promise((resolve) => setTimeout(resolve, 0))
  const focusedAfterCopy = document.activeElement === linkButton
  const feedback = container.querySelector('[role="status"]')?.textContent ?? ''
  await userEvent.keyboard('{Tab}')

  const activeElement = document.activeElement
  const nextFocusedAction =
    activeElement === null
      ? ''
      : String(activeElement.getAttribute('aria-label'))
  expect(
    `${String(focusedAfterCopy)}\n${feedback}\n${nextFocusedAction}`,
  ).toEqual('true\nMessage link copied\nCopy text')
})

it('keeps desktop actions accessible while a pointer-focused button retains focus', async () => {
  const writeText = vi.fn<(text: string) => Promise<void>>(() =>
    Promise.resolve(),
  )
  Object.defineProperty(navigator, 'clipboard', {
    configurable: true,
    value: { writeText },
  })
  render()
  await hoverMessage()
  const message = container.querySelector<HTMLElement>('.message-actions')
  const toolbar = container.querySelector<HTMLElement>(
    '.message-actions-toolbar',
  )
  const button = toolbar?.querySelector<HTMLButtonElement>('button')
  if (button !== null && button !== undefined) await userEvent.click(button)
  if (message !== null) await userEvent.unhover(message)

  const actual = [
    toolbar === null ? 'missing' : getComputedStyle(toolbar).opacity,
    toolbar?.getAttribute('aria-hidden') ?? 'missing',
    String(button?.tabIndex ?? 'missing'),
    String(message?.hasAttribute('data-keyboard-actions-available') ?? false),
    String(document.activeElement === button),
  ].join('\n')
  expect(actual).toEqual('1\nfalse\n0\ntrue\ntrue')
})

it('opens the mobile actions sheet after a touch long press', async () => {
  render({ isMobile: true, menuOpen: false })
  const message = container.querySelector('.message-actions')
  act(() => {
    message?.dispatchEvent(
      new PointerEvent('pointerdown', {
        bubbles: true,
        pointerId: 3,
        pointerType: 'touch',
        button: 0,
        clientX: 20,
        clientY: 20,
      }),
    )
  })
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 550))
  })

  const dialog = document.body.querySelector('[role="dialog"]')
  expect(
    `${dialog?.getAttribute('aria-label') ?? ''}\n${Array.from(
      dialog?.querySelectorAll('[role="menuitem"]') ?? [],
    )
      .map((item) => item.textContent)
      .join('\n')}`,
  ).toEqual('Message actions\nCopy link\nCopy text\nCancel')
})

it('opens the touch actions sheet in the desktop layout', async () => {
  render({ isMobile: false, menuOpen: false })
  const message = container.querySelector('.message-actions')
  act(() => {
    message?.dispatchEvent(
      new PointerEvent('pointerdown', {
        bubbles: true,
        pointerId: 7,
        pointerType: 'touch',
        button: 0,
        clientX: 20,
        clientY: 20,
      }),
    )
  })
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 550))
  })

  expect(
    document.body
      .querySelector('[role="dialog"]')
      ?.getAttribute('aria-label') ?? '',
  ).toEqual('Message actions')
})

it('cancels the mobile actions sheet when a touch ends early', async () => {
  render({ isMobile: true, menuOpen: false })
  const message = container.querySelector('.message-actions')
  act(() => {
    message?.dispatchEvent(
      new PointerEvent('pointerdown', {
        bubbles: true,
        pointerId: 5,
        pointerType: 'touch',
        button: 0,
      }),
    )
    message?.dispatchEvent(
      new PointerEvent('pointerup', {
        bubbles: true,
        pointerId: 5,
        pointerType: 'touch',
        button: 0,
      }),
    )
  })
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 550))
  })

  expect(document.body.querySelector('[role="dialog"]') !== null).toEqual(false)
})

it('cancels the mobile actions sheet when a touch moves', async () => {
  render({ isMobile: true, menuOpen: false })
  const message = container.querySelector('.message-actions')
  act(() => {
    message?.dispatchEvent(
      new PointerEvent('pointerdown', {
        bubbles: true,
        pointerId: 6,
        pointerType: 'touch',
        button: 0,
        clientX: 20,
        clientY: 20,
      }),
    )
    message?.dispatchEvent(
      new PointerEvent('pointermove', {
        bubbles: true,
        pointerId: 6,
        pointerType: 'touch',
        button: 0,
        clientX: 31,
        clientY: 20,
      }),
    )
  })
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 550))
  })

  expect(document.body.querySelector('[role="dialog"]') !== null).toEqual(false)
})

it('does not open the mobile actions sheet for a mouse press', () => {
  render({ isMobile: true, menuOpen: false })
  const message = container.querySelector('.message-actions')
  act(() => {
    message?.dispatchEvent(
      new PointerEvent('pointerdown', {
        bubbles: true,
        pointerId: 4,
        pointerType: 'mouse',
        button: 0,
      }),
    )
  })
  expect(document.body.querySelector('[role="dialog"]') !== null).toEqual(false)
})

it('portals the sheet and stops its pointer events from reaching its message', async () => {
  const onPointerDown = vi.fn()
  root ??= createRoot(container)
  act(() => {
    root?.render(
      <div onPointerDown={onPointerDown}>
        <MessageActions
          isMobile={false}
          messageId="message-fixture"
          sessionId="session-fixture"
          text="Retries now stop after the configured limit."
          menuOpen={false}
        >
          <p>Retries now stop after the configured limit.</p>
        </MessageActions>
      </div>,
    )
  })
  const message = container.querySelector('.message-actions')
  act(() => {
    message?.dispatchEvent(
      new PointerEvent('pointerdown', {
        bubbles: true,
        pointerId: 7,
        pointerType: 'touch',
        button: 0,
      }),
    )
  })
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 550))
  })
  const dialog = document.body.querySelector('[role="dialog"]')
  const isPortaled = dialog !== null && !container.contains(dialog)
  const toolbar = container.querySelector<HTMLElement>(
    '.message-actions-toolbar',
  )
  const toolbarButton = toolbar?.querySelector<HTMLButtonElement>('button')
  const portalFocusState = `${toolbar?.getAttribute('aria-hidden') ?? 'missing'}\n${String(toolbarButton?.tabIndex ?? 'missing')}`
  const pointerDownCallsBeforeSheet = onPointerDown.mock.calls.length
  const cancel = document.body.querySelector<HTMLButtonElement>(
    '.message-actions-cancel',
  )
  act(() => {
    cancel?.dispatchEvent(
      new PointerEvent('pointerdown', {
        bubbles: true,
        pointerId: 8,
        pointerType: 'touch',
        button: 0,
      }),
    )
    cancel?.click()
  })
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 550))
  })

  const actual = [
    String(isPortaled),
    portalFocusState,
    String(onPointerDown.mock.calls.length - pointerDownCallsBeforeSheet),
    String(document.body.querySelector('[role="dialog"]') !== null),
  ].join('\n')
  const expected = 'true\ntrue\n-1\n0\nfalse'
  expect(actual).toEqual(expected)
})

it.each([
  ['a markdown link', <a href="/fixture">fixture link</a>],
  ['inline code', <code>fixture()</code>],
])('preserves native long press on %s', async (_target, child) => {
  render({
    isMobile: true,
    children: <p>{child}</p>,
  })
  const message = container.querySelector('.message-actions')
  const target = message?.querySelector('a, code')
  if (target === null || target === undefined) {
    throw new Error('Expected a markdown link or code target')
  }
  const contextMenu = new MouseEvent('contextmenu', {
    bubbles: true,
    cancelable: true,
  })
  act(() => {
    target.dispatchEvent(
      new PointerEvent('pointerdown', {
        bubbles: true,
        pointerId: 9,
        pointerType: 'touch',
        button: 0,
      }),
    )
    target.dispatchEvent(contextMenu)
  })
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 550))
  })

  const actual = `${String(contextMenu.defaultPrevented)}\n${String(
    document.body.querySelector('[role="dialog"]') !== null,
  )}`
  const expected = 'false\nfalse'
  expect(actual).toEqual(expected)
})
