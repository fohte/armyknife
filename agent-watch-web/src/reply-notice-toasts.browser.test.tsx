import { act, useEffect } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import {
  ReplyNoticeToastsProvider,
  useReplyNoticeToasts,
} from '#reply-notice-toasts'
import type { ReplyNotice } from '#reply-notices'

let container: HTMLDivElement
let root: Root | null = null

function notice(
  sessionId: string,
  detail: string,
  replyId = `inbox-item:${sessionId}`,
): ReplyNotice {
  return {
    replyId,
    sessionId,
    sessionTitle: `Session ${sessionId}`,
    kind: 'Question',
    iconKind: 'Question',
    detail,
    sortAt: 1_900_000_000_000,
  }
}

function Probe({
  notices,
  onOpen,
}: {
  notices: readonly ReplyNotice[]
  onOpen: (current: ReplyNotice) => void
}) {
  const toasts = useReplyNoticeToasts()
  const registerOpenHandler = toasts?.registerOpenHandler

  useEffect(() => {
    registerOpenHandler?.(onOpen)
    return () => registerOpenHandler?.(null)
  }, [onOpen, registerOpenHandler])

  return (
    <>
      <button
        data-action="notify"
        onClick={() => toasts?.notify(notices)}
        type="button"
      >
        Notify
      </button>
      <button
        data-action="open"
        onClick={() => {
          const [firstNotice] = notices
          if (firstNotice !== undefined) toasts?.open(firstNotice)
        }}
        type="button"
      >
        Open
      </button>
      <button
        data-action="dismiss-first"
        onClick={() => {
          const [firstNotice] = notices
          if (firstNotice !== undefined) toasts?.dismiss(firstNotice.sessionId)
        }}
        type="button"
      >
        Dismiss first
      </button>
      <button
        data-action="dismiss-all"
        onClick={() => toasts?.dismissAll()}
        type="button"
      >
        Dismiss all
      </button>
      <output data-testid="notice-state">
        {JSON.stringify(
          toasts?.state.entries.map(({ notice: current }) => ({
            sessionId: current.sessionId,
            kind: current.kind,
            detail: current.detail,
          })) ?? [],
        )}
      </output>
    </>
  )
}

function render(notices: readonly ReplyNotice[], onOpen = vi.fn()) {
  act(() => {
    root?.render(
      <ReplyNoticeToastsProvider>
        <Probe notices={notices} onOpen={onOpen} />
      </ReplyNoticeToastsProvider>,
    )
  })
}

function click(action: string) {
  const button = container.querySelector<HTMLButtonElement>(
    `[data-action="${action}"]`,
  )
  if (button === null) throw new Error(`Missing button for ${action}`)
  act(() => {
    button.click()
  })
}

function stateText() {
  return container.querySelector('[data-testid="notice-state"]')?.textContent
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
  vi.useRealTimers()
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

it('dismisses a notice after eight seconds', () => {
  vi.useFakeTimers()
  render([notice('first', 'First reply')])
  click('notify')

  expect(stateText()).toEqual(
    '[{"sessionId":"first","kind":"Question","detail":"First reply"}]',
  )
  act(() => {
    vi.advanceTimersByTime(7_999)
  })
  expect(stateText()).toEqual(
    '[{"sessionId":"first","kind":"Question","detail":"First reply"}]',
  )
  act(() => {
    vi.advanceTimersByTime(1)
  })
  expect(stateText()).toEqual('[]')
})

it('resets a session timer when its notice is replaced', () => {
  vi.useFakeTimers()
  const firstNotice = notice('first', 'First reply')
  const newerNotice = notice('first', 'New reply', 'inbox-item:first-new')
  render([firstNotice])
  click('notify')
  act(() => {
    vi.advanceTimersByTime(5_000)
  })
  render([newerNotice])
  click('notify')

  expect(stateText()).toEqual(
    '[{"sessionId":"first","kind":"Question","detail":"New reply"}]',
  )
  act(() => {
    vi.advanceTimersByTime(5_000)
  })
  expect(stateText()).toEqual(
    '[{"sessionId":"first","kind":"Question","detail":"New reply"}]',
  )
  act(() => {
    vi.advanceTimersByTime(3_000)
  })
  expect(stateText()).toEqual('[]')
})

it('opens a notice through its registered handler and removes the toast', () => {
  const current = notice('first', 'First reply')
  const onOpen = vi.fn()
  render([current], onOpen)
  click('notify')
  click('open')

  expect(onOpen.mock.calls).toEqual([[current]])
  expect(stateText()).toEqual('[]')
})

it('dismisses one notice or all notices', () => {
  render([notice('first', 'First reply'), notice('second', 'Second reply')])
  click('notify')
  click('dismiss-first')

  expect(stateText()).toEqual(
    '[{"sessionId":"second","kind":"Question","detail":"Second reply"}]',
  )
  click('dismiss-all')
  expect(stateText()).toEqual('[]')
})
