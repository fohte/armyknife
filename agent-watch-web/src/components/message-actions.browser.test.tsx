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
  root ??= createRoot(container)
  act(() => {
    root?.render(
      <MessageActions
        isMobile={false}
        messageId="message-fixture"
        sessionId="session-fixture"
        text="Retries now stop after the configured limit."
        menuOpen
        {...props}
      >
        <p>Retries now stop after the configured limit.</p>
      </MessageActions>,
    )
  })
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

  const button = container.querySelector<HTMLButtonElement>('button')
  if (button !== null) await userEvent.click(button)
  await new Promise((resolve) => setTimeout(resolve, 0))

  expect(writeText.mock.calls).toEqual([
    [
      `${window.location.origin}/sessions/example?session=session-fixture&message=message-fixture`,
    ],
  ])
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

  const button = container.querySelector<HTMLButtonElement>(
    '[aria-label="Copy text"]',
  )
  if (button !== null) await userEvent.click(button)
  await new Promise((resolve) => setTimeout(resolve, 0))

  expect(writeText.mock.calls).toEqual([
    ['Retries now stop after the configured limit.'],
  ])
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
  render()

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
  render({ messageId: undefined })

  expect(
    Array.from(container.querySelectorAll('button')).map(
      (button) => button.getAttribute('aria-label') ?? button.textContent,
    ),
  ).toEqual(['Copy text'])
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

  const dialog = container.querySelector('[role="dialog"]')
  expect(
    `${dialog?.getAttribute('aria-label') ?? ''}\n${Array.from(
      dialog?.querySelectorAll('[role="menuitem"]') ?? [],
    )
      .map((item) => item.textContent)
      .join('\n')}`,
  ).toEqual('Message actions\nCopy link\nCopy text')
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

  expect(container.querySelector('[role="dialog"]') !== null).toEqual(false)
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

  expect(container.querySelector('[role="dialog"]') !== null).toEqual(false)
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
  expect(container.querySelector('[role="dialog"]') !== null).toEqual(false)
})
