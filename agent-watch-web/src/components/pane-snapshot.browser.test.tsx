import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { PaneSnapshot } from '#components/pane-snapshot'

let container: HTMLDivElement
let root: Root | null = null

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  container.style.width = '390px'
  document.body.append(container)
  root = createRoot(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.unstubAllGlobals()
})

function render({
  location,
  isMobile = false,
}: {
  location?: string
  isMobile?: boolean
}) {
  act(() => {
    root?.render(
      <PaneSnapshot
        snapshot={{
          content: 'Waiting for input…',
          capturedAt: '2026-01-01T05:32:00.000Z',
          ...(location === undefined ? {} : { location }),
        }}
        loading={false}
        error={null}
        isMobile={isMobile}
        onRefresh={() => undefined}
      />,
    )
  })
}

function element(selector: string) {
  const found = container.querySelector<HTMLElement>(selector)
  if (found === null) throw new Error(`Expected ${selector}`)
  return found
}

it.each([
  {
    name: 'desktop',
    props: { location: 'sample:2.1' },
    expected: 'sample:2.1',
  },
  {
    name: 'phone',
    props: { location: 'sample:2.1', isMobile: true },
    expected: 'sample:2.1',
  },
  { name: 'desktop without a location', props: {}, expected: '' },
  {
    name: 'phone without a location',
    props: { isMobile: true },
    expected: '',
  },
])('shows the pane target on $name', ({ props, expected }) => {
  render(props)

  expect(element('.stuck-pane-snapshot-target').textContent).toBe(expected)
})

it.each([
  { name: 'desktop', isMobile: false },
  { name: 'phone', isMobile: true },
])('cuts off only a long session name on $name', ({ isMobile }) => {
  const fixedWidths = () =>
    Array.from(
      container.querySelectorAll<HTMLElement>(
        '.stuck-pane-snapshot-window, .stuck-pane-snapshot-updated, .stuck-pane-snapshot-refresh',
      ),
      (found) => found.getBoundingClientRect().width,
    )
  render({ location: 'a:12.3', isMobile })
  const shortWidths = fixedWidths()

  render({ location: `${'long-session-name-'.repeat(6)}:12.3`, isMobile })

  const layoutOutput = () => {
    const session = element('.stuck-pane-snapshot-session')
    const paneNumber = element('.stuck-pane-snapshot-window')
    return {
      sessionTruncated: session.scrollWidth > session.clientWidth,
      sessionOverflow: getComputedStyle(session).overflow,
      sessionTextOverflow: getComputedStyle(session).textOverflow,
      paneNumber: paneNumber.textContent,
      paneNumberInsideTarget:
        paneNumber.getBoundingClientRect().right <=
        element('.stuck-pane-snapshot-target').getBoundingClientRect().right,
      widths: fixedWidths(),
    }
  }
  expect(layoutOutput()).toEqual({
    sessionTruncated: true,
    sessionOverflow: 'hidden',
    sessionTextOverflow: 'ellipsis',
    paneNumber: ':12.3',
    paneNumberInsideTarget: true,
    widths: shortWidths,
  })
})
