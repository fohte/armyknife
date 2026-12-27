import '#index.css'

import { act, type ComponentProps } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { MobileNavigationActions } from '#components/mobile-navigation-actions'

let container: HTMLDivElement
let root: Root | null = null

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

it('opens new session from the Inbox header without an Activity entry', async () => {
  const onNewSession = vi.fn()
  const args: ComponentProps<typeof MobileNavigationActions> = {
    onOpenNavigation: () => undefined,
    onOpenPalette: () => undefined,
    onNewSession,
  }
  root = createRoot(container)
  act(() => {
    root?.render(<MobileNavigationActions {...args} />)
  })
  const newSessionButton = container.querySelector<HTMLButtonElement>(
    '[aria-label="New session"]',
  )
  if (newSessionButton === null)
    throw new Error('New session button is missing')

  await act(async () => {
    await userEvent.click(newSessionButton)
  })

  const snapshot = () => ({
    newSessionCalls: onNewSession.mock.calls,
    activityButton: container.querySelector('.async-action-activity-button'),
  })
  expect(snapshot()).toEqual({
    newSessionCalls: [[]],
    activityButton: null,
  })
})

it('marks an unopened starred reply in the Inbox navigation button', () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <MobileNavigationActions
        starredSessionReplied
        onOpenNavigation={() => undefined}
        onOpenPalette={() => undefined}
      />,
    )
  })

  const button = container.querySelector<HTMLButtonElement>(
    '.mobile-nav-action[aria-label="Open navigation, a starred session replied"]',
  )
  const mark = button?.querySelector('.mobile-nav-replied')
  const navigationMark = () => ({
    label: button?.getAttribute('aria-label'),
    failureMark: button?.querySelector('.mobile-nav-failure') !== null,
    replyMark: mark !== null,
    markColor:
      mark === null || mark === undefined
        ? null
        : getComputedStyle(mark).backgroundColor,
  })

  expect(navigationMark()).toEqual({
    label: 'Open navigation, a starred session replied',
    failureMark: false,
    replyMark: true,
    markColor: 'rgb(251, 191, 36)',
  })
})

it('gives Activity failures priority over an unopened starred reply', () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <MobileNavigationActions
        activityFailed
        starredSessionReplied
        onOpenNavigation={() => undefined}
        onOpenPalette={() => undefined}
      />,
    )
  })

  const button = container.querySelector<HTMLButtonElement>(
    '.mobile-nav-action[aria-label="Open navigation, Activity has a failure"]',
  )
  const mark = button?.querySelector('.mobile-nav-failure')

  const navigationMark = () => ({
    label: button?.getAttribute('aria-label'),
    failureMark: mark !== null,
    replyMark: button?.querySelector('.mobile-nav-replied') !== null,
    markColor:
      mark === null || mark === undefined
        ? null
        : getComputedStyle(mark).backgroundColor,
  })

  expect(navigationMark()).toEqual({
    label: 'Open navigation, Activity has a failure',
    failureMark: true,
    replyMark: false,
    markColor: 'rgb(248, 113, 113)',
  })
})
