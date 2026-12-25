import '#index.css'

import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { page } from 'vitest/browser'

import { NewSessionStarting } from '#components/new-session-starting'

let container: HTMLDivElement
let root: Root

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  container.style.cssText = 'display: flex; flex-direction: column'
  document.body.append(container)
  root = createRoot(container)
})

afterEach(() => {
  act(() => {
    root.unmount()
  })
  container.remove()
  vi.unstubAllGlobals()
})

function requireElement(selector: string): HTMLElement {
  const element = container.querySelector<HTMLElement>(selector)
  if (element === null) {
    throw new Error(`Expected ${selector} was not rendered`)
  }
  return element
}

const scroller = () => requireElement('.new-session-starting-timeline')

// The space between the start of the message and the top of the timeline.
const startGap = () =>
  Math.round(
    requireElement('.chat-user-group').getBoundingClientRect().top -
      scroller().getBoundingClientRect().top,
  )

// The space between the starting row and the bottom of the timeline.
const endGap = () =>
  Math.round(
    scroller().getBoundingClientRect().bottom -
      requireElement('.async-action-item--line').getBoundingClientRect().bottom,
  )

// Scrolls to each end of the timeline and reads the space left there.
function scrolledGaps() {
  scroller().scrollTop = 0
  const start = startGap()
  scroller().scrollTop = scroller().scrollHeight
  return { start, end: endGap() }
}

const firstView = () => ({ startHidden: startGap() < 0, end: endGap() })

const longMessage = Array.from(
  { length: 60 },
  (_, index) => `line ${String(index + 1)}`,
).join('\n')

describe.each([
  { name: 'PC', isMobile: false, width: 1280, padding: 24 },
  { name: 'phone', isMobile: true, width: 390, padding: 20 },
])('on $name', ({ isMobile, width, padding }) => {
  async function render(initialMessage: string, height: number) {
    await page.viewport(width, 800)
    container.style.height = `${String(height)}px`
    act(() => {
      root.render(
        <NewSessionStarting
          pendingLaunch={{
            request: {
              directory: '/example/project',
              engine: 'claude',
              worktree: false,
              initialMessage,
            },
            startedAt: new Date('2026-05-06T12:03:00Z').getTime(),
          }}
          isMobile={isMobile}
        />,
      )
    })
  }

  it('puts a short message at the bottom', async () => {
    await render('A sent first message', 600)

    expect(endGap()).toEqual(padding)
  })

  it('scrolls to both ends of an opened long message', async () => {
    await render(longMessage, 600)
    act(() => {
      requireElement('.folded-user-text-toggle').click()
    })

    expect(scrolledGaps()).toEqual({ start: padding, end: padding })
  })

  it('first shows the starting row on a low screen', async () => {
    await render(longMessage, 300)

    expect(firstView()).toEqual({ startHidden: true, end: padding })
  })
})
