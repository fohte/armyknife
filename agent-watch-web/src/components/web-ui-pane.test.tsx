import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { WebUiPane } from '#components/web-ui-pane'

let container: HTMLDivElement
let root: Root | null = null
const noop = () => undefined

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.unstubAllGlobals()
})

it('shows the URL, new-tab link and full screen button above a web UI', () => {
  const targetUrl = 'https://preview.example.test/review/sample'
  root = createRoot(container)
  act(() => {
    root?.render(
      <WebUiPane
        name="Preview"
        url={targetUrl}
        targetUrlOverride={targetUrl}
        onToggleFullScreen={noop}
      />,
    )
  })

  const snapshot = () => ({
    url: container.querySelector('.web-ui-pane-url')?.textContent,
    link: container.querySelector<HTMLAnchorElement>('a')?.getAttribute('href'),
    buttons: [...container.querySelectorAll('button')].map((button) =>
      button.getAttribute('aria-label'),
    ),
    iframe: container.querySelector('iframe')?.getAttribute('src'),
  })
  expect(snapshot()).toEqual({
    url: targetUrl,
    link: targetUrl,
    buttons: ['Full screen'],
    iframe: targetUrl,
  })
})

it.each([
  {
    name: 'uses the watch host for a local interface',
    url: 'http://127.0.0.1:4100/review/sample',
    hostname: 'localhost',
    expectedUrl: 'http://localhost:4100/review/sample',
  },
  {
    name: 'uses the loopback host for a localhost interface',
    url: 'http://localhost:4100/review/sample',
    hostname: '127.0.0.1',
    expectedUrl: 'http://127.0.0.1:4100/review/sample',
  },
  {
    name: 'keeps a remote interface address',
    url: 'https://preview.example.test/review/sample',
    hostname: 'localhost',
    expectedUrl: 'https://preview.example.test/review/sample',
  },
])('$name', ({ url, hostname, expectedUrl }) => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <WebUiPane
        name="Preview"
        url={url}
        hostname={hostname}
        onToggleFullScreen={noop}
      />,
    )
  })

  const snapshot = () => ({
    url: container.querySelector('.web-ui-pane-url')?.textContent,
    iframe: container.querySelector('iframe')?.getAttribute('src'),
  })
  expect(snapshot()).toEqual({ url: expectedUrl, iframe: expectedUrl })
})

it('uses the exposed URL when opened from a remote watch host', () => {
  const localUrl = 'http://127.0.0.1:4100/review/sample'
  const exposedUrl = 'https://preview.example.test/review/sample'
  root = createRoot(container)
  act(() => {
    root?.render(
      <WebUiPane
        name="Preview"
        url={localUrl}
        exposedUrl={exposedUrl}
        hostname="watch.example.test"
        onToggleFullScreen={noop}
      />,
    )
  })

  const snapshot = () => ({
    url: container.querySelector('.web-ui-pane-url')?.textContent,
    link: container.querySelector<HTMLAnchorElement>('a')?.getAttribute('href'),
    iframe: container.querySelector('iframe')?.getAttribute('src'),
  })
  expect(snapshot()).toEqual({
    url: exposedUrl,
    link: exposedUrl,
    iframe: exposedUrl,
  })
})

it('keeps a malformed interface URL without throwing', () => {
  const url = 'not-a-url'
  root = createRoot(container)
  act(() => {
    root?.render(
      <WebUiPane
        name="Preview"
        url={url}
        hostname="localhost"
        onToggleFullScreen={noop}
      />,
    )
  })

  const snapshot = () => ({
    url: container.querySelector('.web-ui-pane-url')?.textContent,
    link: container.querySelector<HTMLAnchorElement>('a')?.getAttribute('href'),
    iframe: container.querySelector('iframe')?.getAttribute('src'),
  })
  expect(snapshot()).toEqual({ url, link: url, iframe: url })
})

it('keeps the existing local-only availability message and full screen button', () => {
  const url = 'http://127.0.0.1:4100/review/sample'
  root = createRoot(container)
  act(() => {
    root?.render(
      <WebUiPane
        name="Preview"
        url={url}
        hostname="watch.example.test"
        onToggleFullScreen={noop}
      />,
    )
  })

  const snapshot = () => ({
    iframe: container.querySelector('iframe')?.getAttribute('src') ?? null,
    status: container.querySelector('[role="status"]')?.textContent,
    url: container.querySelector('.web-ui-pane-url')?.textContent,
    buttons: [...container.querySelectorAll('button')].map((button) =>
      button.getAttribute('aria-label'),
    ),
  })
  expect(snapshot()).toEqual({
    iframe: null,
    status: `This interface is unavailable outside this machine. Local URL: ${url}`,
    url,
    buttons: ['Full screen'],
  })
})
