import { act, useEffect } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { ReplyNoticeToast } from '#components/reply-notice-toast'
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
      <button
        data-action="reconcile-empty"
        onClick={() => toasts?.reconcile(new Map())}
        type="button"
      >
        Reconcile empty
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
      <div
        className="async-action-toast-stack"
        data-testid="toast-stack"
        tabIndex={-1}
      >
        <ReplyNoticeToast
          entries={toasts?.state.entries ?? []}
          grouped={toasts?.state.grouped ?? false}
          onDismiss={(sessionId) => toasts?.dismiss(sessionId)}
          onDismissAll={() => toasts?.dismissAll()}
          onOpen={(current) => toasts?.open(current)}
        />
      </div>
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

function clickToastButton(label: string, focus = false) {
  const button = container.querySelector<HTMLButtonElement>(
    `button[aria-label="${label}"]`,
  )
  if (button === null) throw new Error(`Missing toast button for ${label}`)
  if (focus) button.focus()
  act(() => {
    button.click()
  })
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

it('opens a notice through the visible button and removes the toast', () => {
  const current = notice('first', 'First reply')
  const onOpen = vi.fn()
  render([current], onOpen)
  click('notify')
  clickToastButton('Open Question reply from Session first: First reply')

  expect(onOpen.mock.calls).toEqual([[current]])
  expect(stateText()).toEqual('[]')
})

it('opens a grouped row and keeps the group when one row is dismissed', () => {
  const first = notice('first', 'First reply')
  const second = notice('second', 'Second reply')
  const third = notice('third', 'Third reply')
  const onOpen = vi.fn()
  render([first, second, third], onOpen)
  click('notify')

  clickToastButton('Open Question reply from Session second')

  expect(onOpen.mock.calls).toEqual([[second]])
  expect(stateText()).toEqual(
    '[{"sessionId":"third","kind":"Question","detail":"Third reply"},{"sessionId":"first","kind":"Question","detail":"First reply"}]',
  )
  expect(
    container
      .querySelector('.reply-notice-toast--grouped')
      ?.getAttribute('aria-label'),
  ).toEqual('2 sessions replied')
})

it('dismisses one notice or all notices through the visible buttons', () => {
  render([notice('first', 'First reply'), notice('second', 'Second reply')])
  click('notify')
  clickToastButton('Dismiss reply from Session first')

  expect(stateText()).toEqual(
    '[{"sessionId":"second","kind":"Question","detail":"Second reply"}]',
  )
  render([
    notice('first', 'First reply'),
    notice('second', 'Second reply'),
    notice('third', 'Third reply'),
  ])
  click('notify')
  clickToastButton('Dismiss replies from all sessions')
  expect(stateText()).toEqual('[]')
})

it('returns focus to the toast stack when its focused notice is dismissed', async () => {
  render([notice('first', 'First reply')])
  click('notify')
  clickToastButton('Dismiss reply from Session first', true)

  await Promise.resolve()
  expect(document.activeElement).toEqual(
    container.querySelector('[data-testid="toast-stack"]'),
  )
})

it('expires a grouped toast eight seconds after the latest reply', () => {
  vi.useFakeTimers()
  const current = [notice('first', 'First reply')]
  const onOpen = vi.fn()
  render(current, onOpen)
  click('notify')

  act(() => {
    vi.advanceTimersByTime(3_000)
  })
  render([notice('second', 'Second reply')], onOpen)
  click('notify')
  act(() => {
    vi.advanceTimersByTime(3_000)
  })
  render([notice('third', 'Third reply')], onOpen)
  click('notify')

  act(() => {
    vi.advanceTimersByTime(4_000)
  })
  render([notice('first', 'Newest reply', 'inbox-item:first-new')], onOpen)
  click('notify')
  expect(stateText()).toEqual(
    '[{"sessionId":"first","kind":"Question","detail":"Newest reply"},{"sessionId":"third","kind":"Question","detail":"Third reply"},{"sessionId":"second","kind":"Question","detail":"Second reply"}]',
  )

  act(() => {
    vi.advanceTimersByTime(7_999)
  })
  expect(
    container
      .querySelector('.reply-notice-toast--grouped')
      ?.getAttribute('aria-label'),
  ).toEqual('3 sessions replied')
  expect(stateText()).toEqual(
    '[{"sessionId":"first","kind":"Question","detail":"Newest reply"},{"sessionId":"third","kind":"Question","detail":"Third reply"},{"sessionId":"second","kind":"Question","detail":"Second reply"}]',
  )

  act(() => {
    vi.advanceTimersByTime(1)
  })
  expect(stateText()).toEqual('[]')
})

it('cancels the grouped timer when reconciliation removes every row', () => {
  vi.useFakeTimers()
  render([
    notice('first', 'First reply'),
    notice('second', 'Second reply'),
    notice('third', 'Third reply'),
  ])
  click('notify')
  act(() => {
    vi.advanceTimersByTime(1_000)
  })
  click('reconcile-empty')
  render([notice('fresh', 'Fresh reply')])
  click('notify')

  act(() => {
    vi.advanceTimersByTime(7_000)
  })
  expect(stateText()).toEqual(
    '[{"sessionId":"fresh","kind":"Question","detail":"Fresh reply"}]',
  )
  act(() => {
    vi.advanceTimersByTime(1_000)
  })
  expect(stateText()).toEqual('[]')
})
