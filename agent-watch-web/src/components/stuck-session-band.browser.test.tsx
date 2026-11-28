import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { StuckSessionBand } from '#components/stuck-session-band'

let container: HTMLDivElement

function textContent(selector: string): string | null {
  const element = container.querySelector(selector)
  return element === null ? null : element.textContent
}

function bandOutput(calls: string[]) {
  const buttons = Array.from(
    container.querySelectorAll<HTMLButtonElement>(
      '.stuck-session-band-actions button',
    ),
  )
  return {
    heading: textContent('strong'),
    detail: textContent('.stuck-session-band-copy span'),
    buttons: buttons.map((button) => button.innerText.trim()),
    calls,
  }
}
let root: Root | null = null

function render(isMobile: boolean) {
  const calls: string[] = []
  act(() => {
    root?.render(
      <StuckSessionBand
        startedAt={undefined}
        startKind={isMobile ? 'sent' : 'resumed'}
        isMobile={isMobile}
        canOpenInTerminal
        paneVisible={false}
        pane={<pre>captured pane</pre>}
        onTogglePane={() => calls.push('toggle')}
        onOpenInTerminal={() => calls.push('terminal')}
        onRetry={() => calls.push('retry')}
        onClose={() => calls.push('close')}
      />,
    )
  })
  return calls
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.unstubAllGlobals()
})

it('shows the stuck actions and copy on desktop', async () => {
  const calls = render(false)
  const buttons = Array.from(
    container.querySelectorAll<HTMLButtonElement>(
      '.stuck-session-band-actions button',
    ),
  )
  for (const button of buttons) await userEvent.click(button)

  expect(bandOutput(calls)).toEqual({
    heading: "Session hasn't started",
    detail: 'Resumed at — · no reply after 20 s',
    buttons: ['Show pane', 'Open in terminal', 'Retry', 'Close session'],
    calls: ['toggle', 'terminal', 'retry', 'close'],
  })
})

it('shows the stuck actions and copy on a phone', async () => {
  const calls = render(true)
  const buttons = Array.from(
    container.querySelectorAll<HTMLButtonElement>(
      '.stuck-session-band-actions button',
    ),
  )
  for (const button of buttons) await userEvent.click(button)

  expect(bandOutput(calls)).toEqual({
    heading: "Session hasn't started",
    detail: 'Sent at — · no reply after 20 s',
    buttons: ['Show pane', 'Retry', 'Close session'],
    calls: ['toggle', 'retry', 'close'],
  })
})
