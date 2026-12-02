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
  window.getSelection()?.removeAllRanges()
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

it.each([
  { device: 'desktop', isMobile: false },
  { device: 'phone', isMobile: true },
])(
  'copies the original message text from the $device menu',
  async ({ isMobile }) => {
    const writeText = vi.fn<(text: string) => Promise<void>>(() =>
      Promise.resolve(),
    )
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText },
    })
    if (isMobile) container.style.paddingTop = '60px'
    render({ isMobile, menuOpen: isMobile })
    if (!isMobile) await hoverMessage()

    const button = container.querySelector<HTMLButtonElement>(
      '[aria-label="Copy text"]',
    )
    if (button !== null) await userEvent.click(button)
    await new Promise((resolve) => setTimeout(resolve, 0))

    const actual = `${JSON.stringify(writeText.mock.calls)}\n${container.querySelector('[role="status"]')?.textContent ?? ''}`
    const expected = `${JSON.stringify([['Retries now stop after the configured limit.']])}\nMessage text copied`
    expect(actual).toEqual(expected)
  },
)

it('opens the phone copy menu when the message body is tapped', async () => {
  const onMobileMessageTap = vi.fn<(index: number | null) => void>()
  render({
    isMobile: true,
    messageActionsIndex: 9,
    onMobileMessageTap,
  })
  const message = container.querySelector<HTMLElement>('.message-actions')
  if (message !== null) await userEvent.click(message)

  expect(onMobileMessageTap.mock.calls).toEqual([[9]])
})

it('clears an active text selection without opening the phone menu', () => {
  const onMobileMessageTap = vi.fn<(index: number | null) => void>()
  render({
    isMobile: true,
    messageActionsIndex: 9,
    onMobileMessageTap,
  })
  const text = container.querySelector('p')
  const selection = window.getSelection()
  const range = document.createRange()
  if (text !== null && text.firstChild !== null) {
    range.selectNodeContents(text)
    selection?.addRange(range)
  }
  act(() => {
    text?.dispatchEvent(
      new PointerEvent('pointerdown', {
        bubbles: true,
        pointerId: 4,
        pointerType: 'touch',
        button: 0,
      }),
    )
    text?.dispatchEvent(new MouseEvent('click', { bubbles: true }))
  })

  const actual = `${selection?.toString() ?? ''}\n${JSON.stringify(onMobileMessageTap.mock.calls)}`
  expect(actual).toEqual('\n[[null]]')
})

it('keeps a phone message link clickable without opening the copy menu', async () => {
  const onMobileMessageTap = vi.fn<(index: number | null) => void>()
  let clickDefaultPrevented: boolean | null = null
  render({
    children: <a href="#fixture-link">Open the linked page</a>,
    isMobile: true,
    messageActionsIndex: 9,
    onMobileMessageTap,
  })
  const link = container.querySelector<HTMLAnchorElement>('a')
  link?.addEventListener('click', (event) => {
    clickDefaultPrevented = event.defaultPrevented
  })
  if (link !== null) await userEvent.click(link)

  const actual = `${String(clickDefaultPrevented)}\n${JSON.stringify(onMobileMessageTap.mock.calls)}`
  expect(actual).toEqual('false\n[]')
})

it.each([
  {
    caseName: 'button',
    children: <button type="button">Run action</button>,
    selector: 'button',
  },
  {
    caseName: 'input',
    children: <input aria-label="Enable option" type="checkbox" />,
    selector: 'input',
  },
  {
    caseName: 'textarea',
    children: <textarea aria-label="Edit message" />,
    selector: 'textarea',
  },
  {
    caseName: 'select',
    children: (
      <select aria-label="Choose option">
        <option>Option A</option>
      </select>
    ),
    selector: 'select',
  },
  {
    caseName: 'summary',
    children: (
      <details>
        <summary>Show details</summary>
        <p>Additional message text.</p>
      </details>
    ),
    selector: 'summary',
  },
  {
    caseName: 'label',
    children: (
      <label>
        <input type="checkbox" /> Enable option
      </label>
    ),
    selector: 'label',
  },
  {
    caseName: 'button role',
    children: (
      <div role="button" tabIndex={0}>
        Run action
      </div>
    ),
    selector: '[role="button"]',
  },
  {
    caseName: 'link role',
    children: (
      <div role="link" tabIndex={0}>
        Open link
      </div>
    ),
    selector: '[role="link"]',
  },
])(
  'does not open the phone copy menu from a $caseName',
  async ({ caseName, children, selector }) => {
    const onMobileMessageTap = vi.fn<(index: number | null) => void>()
    render({
      children,
      isMobile: true,
      messageActionsIndex: 9,
      onMobileMessageTap,
    })
    const control = container.querySelector<HTMLElement>(selector)
    if (control === null) throw new Error(`Expected ${caseName} control`)
    await userEvent.click(control)

    expect(onMobileMessageTap.mock.calls).toEqual([])
  },
)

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

it('does not intercept simulated touch long-press events on phone message text', async () => {
  render({ isMobile: true, menuOpen: false })
  const message = container.querySelector<HTMLElement>('.message-actions')
  const text = message?.querySelector('p')
  const contextMenu = new MouseEvent('contextmenu', {
    bubbles: true,
    cancelable: true,
  })
  act(() => {
    text?.dispatchEvent(
      new PointerEvent('pointerdown', {
        bubbles: true,
        pointerId: 3,
        pointerType: 'touch',
        button: 0,
      }),
    )
  })
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 550))
  })
  act(() => {
    text?.dispatchEvent(contextMenu)
  })

  const actual = [
    String(document.body.querySelector('[role="dialog"]') !== null),
    String(message?.matches('[data-prevent-native-selection="true"]') ?? false),
    text === null || text === undefined
      ? 'missing'
      : getComputedStyle(text).userSelect,
    String(contextMenu.defaultPrevented),
  ].join('\n')
  expect(actual).toEqual('false\nfalse\nauto\nfalse')
})
