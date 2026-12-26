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
  repo = 'example/service',
  isMobile = false,
}: {
  location?: string
  repo?: string
  isMobile?: boolean
}) {
  act(() => {
    root?.render(
      <PaneSnapshot
        repo={repo}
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

function targetElement() {
  const element = container.querySelector<HTMLElement>(
    '.stuck-pane-snapshot-target',
  )
  if (element === null) throw new Error('Expected the pane location')
  return element
}

it.each([
  {
    name: 'desktop',
    props: { location: 'sample:2.1' },
    expected: 'sample:2.1 · example/service',
  },
  {
    name: 'phone',
    props: { location: 'sample:2.1', isMobile: true },
    expected: 'sample:2.1',
  },
  {
    name: 'desktop without a location',
    props: {},
    expected: 'example/service',
  },
  {
    name: 'phone without a location',
    props: { isMobile: true },
    expected: '',
  },
  {
    name: 'desktop without a repository',
    props: { location: 'sample:2.1', repo: '' },
    expected: 'sample:2.1',
  },
])('shows the pane target on $name', ({ props, expected }) => {
  render(props)

  expect(targetElement().textContent).toBe(expected)
})

it('cuts off a long location without shrinking the time or Refresh', () => {
  const headerWidths = () =>
    Array.from(
      container.querySelectorAll<HTMLElement>(
        '.stuck-pane-snapshot-updated, .stuck-pane-snapshot-refresh',
      ),
      (element) => element.getBoundingClientRect().width,
    )
  render({ location: 'a:1.0', repo: '' })
  const shortWidths = headerWidths()

  render({ location: `${'long-session-name-'.repeat(6)}:12.3` })
  const target = targetElement()

  const layoutOutput = () => ({
    truncated: target.scrollWidth > target.clientWidth,
    textOverflow: getComputedStyle(target).textOverflow,
    widths: headerWidths(),
  })
  expect(layoutOutput()).toEqual({
    truncated: true,
    textOverflow: 'ellipsis',
    widths: shortWidths,
  })
})
