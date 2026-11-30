import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { useSessionHistory } from '#session-history'

let container: HTMLDivElement
let root: Root | null = null
let historyState: ReturnType<typeof useSessionHistory> | null = null
let initialUrl: string
let initialHistoryState: unknown

function SessionHistoryHarness() {
  historyState = useSessionHistory()
  return (
    <button
      type="button"
      onClick={() => {
        historyState?.navigateToMessage(
          'fixture-target-session',
          'fixture-message',
        )
      }}
    >
      Open linked message
    </button>
  )
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
  initialUrl = window.location.href
  initialHistoryState = window.history.state
  const url = new URL(window.location.href)
  url.search = '?session=fixture-current-session'
  window.history.replaceState({}, '', url)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  historyState = null
  window.history.replaceState(initialHistoryState, '', initialUrl)
  container.remove()
  vi.unstubAllGlobals()
})

it('retries the linked-message request when the same link is opened again', async () => {
  root = createRoot(container)
  act(() => {
    root?.render(<SessionHistoryHarness />)
  })
  const button = container.querySelector('button')
  if (button === null) throw new Error('Expected the navigation button')

  await userEvent.click(button)
  await userEvent.click(button)

  const snapshot = () => ({
    selectedId: historyState?.selectedId,
    messageId: historyState?.messageId,
    linkedMessageRequestId: historyState?.linkedMessageRequestId,
    urlSession: new URL(window.location.href).searchParams.get('session'),
    urlMessage: new URL(window.location.href).searchParams.get('message'),
  })
  expect(snapshot()).toEqual({
    selectedId: 'fixture-target-session',
    messageId: 'fixture-message',
    linkedMessageRequestId: 2,
    urlSession: 'fixture-target-session',
    urlMessage: 'fixture-message',
  })
})
