import '#index.css'

import { act, type ComponentProps } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { useUndeliveredPromptActions } from '#components/use-undelivered-prompt-actions'

const sessionId = 'fixture-session-id'
const firstMessageId = 'fixture-first-message-id'
const secondMessageId = 'fixture-second-message-id'

let container: HTMLDivElement
let root: Root | null = null

function ActionHarness({
  messageIds,
  ended = false,
  onAction = () => Promise.resolve(true),
  onRefresh = () => Promise.resolve(),
}: {
  messageIds: readonly string[]
  ended?: boolean
  onAction?: (action: string) => Promise<boolean>
  onRefresh?: () => Promise<void>
}) {
  const actions = useUndeliveredPromptActions({
    sessionId,
    onAction,
    onRefresh,
  })
  return (
    <div>
      <button
        data-testid="resend"
        onClick={() => {
          actions.resend(messageIds, ended)
        }}
        type="button"
      >
        Resend
      </button>
      <button
        data-testid="discard"
        onClick={() => {
          actions.discard(messageIds)
        }}
        type="button"
      >
        Discard
      </button>
      <output data-testid="busy">
        {actions.getBusyAction(messageIds) ?? 'idle'}
      </output>
      <output data-testid="error">{actions.getError(messageIds) ?? ''}</output>
    </div>
  )
}

function renderHarness(props: ComponentProps<typeof ActionHarness>) {
  root ??= createRoot(container)
  act(() => {
    root?.render(<ActionHarness {...props} />)
  })
}

function getButton(testId: string) {
  const button = container.querySelector<HTMLButtonElement>(
    `[data-testid="${testId}"]`,
  )
  if (button === null) throw new Error(`Missing ${testId} button`)
  return button
}

function requestUrl(input: RequestInfo | URL) {
  if (typeof input === 'string') return input
  if (input instanceof URL) return input.href
  return input.url
}

function requestSnapshot(fetchMock: ReturnType<typeof vi.fn<typeof fetch>>) {
  return fetchMock.mock.calls.map(([input, init]) => ({
    url: requestUrl(input),
    method: init?.method ?? 'GET',
  }))
}

function basicActionSnapshot(
  fetchMock: ReturnType<typeof vi.fn<typeof fetch>>,
  onRefresh: ReturnType<typeof vi.fn>,
) {
  return {
    requests: requestSnapshot(fetchMock),
    refreshes: onRefresh.mock.calls.length,
  }
}

function resumeActionSnapshot(
  fetchMock: ReturnType<typeof vi.fn<typeof fetch>>,
  onRefresh: ReturnType<typeof vi.fn>,
  onAction: ReturnType<typeof vi.fn>,
) {
  return {
    actions: onAction.mock.calls,
    requests: requestSnapshot(fetchMock),
    refreshes: onRefresh.mock.calls.length,
  }
}

function partialFailureSnapshot(
  fetchMock: ReturnType<typeof vi.fn<typeof fetch>>,
  onRefresh: ReturnType<typeof vi.fn>,
) {
  return {
    requests: requestSnapshot(fetchMock),
    busy: container.querySelector('[data-testid="busy"]')?.textContent,
    error: container.querySelector('[data-testid="error"]')?.textContent,
    refreshes: onRefresh.mock.calls.length,
  }
}

function resumeRejectionSnapshot(
  fetchMock: ReturnType<typeof vi.fn<typeof fetch>>,
  onRefresh: ReturnType<typeof vi.fn>,
  onAction: ReturnType<typeof vi.fn>,
) {
  return {
    actions: onAction.mock.calls,
    requests: requestSnapshot(fetchMock),
    busy: container.querySelector('[data-testid="busy"]')?.textContent,
    error: container.querySelector('[data-testid="error"]')?.textContent,
    refreshes: onRefresh.mock.calls.length,
  }
}

function actionsResponse(startup?: 'pending') {
  return Response.json({
    message: true,
    answerQuestion: true,
    ...(startup === undefined ? {} : { startup }),
    interrupt: true,
    openInTerminal: true,
    rewind: true,
  })
}

function refreshSignal() {
  let signal: (() => void) | undefined
  const reached = new Promise<void>((resolve) => {
    signal = resolve
  })
  const onRefresh = vi.fn(() => {
    signal?.()
    return Promise.resolve()
  })
  return { onRefresh, reached }
}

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

it('resends an undelivered prompt and refreshes the conversation', async () => {
  const fetchMock = vi.fn<typeof fetch>(() =>
    Promise.resolve(
      Response.json({ ok: true, queuedPromptId: 'fixture-replacement-id' }),
    ),
  )
  const { onRefresh, reached } = refreshSignal()
  vi.stubGlobal('fetch', fetchMock)
  renderHarness({ messageIds: [firstMessageId], onRefresh })

  await act(async () => {
    await userEvent.click(getButton('resend'))
    await reached
  })

  expect(basicActionSnapshot(fetchMock, onRefresh)).toEqual({
    requests: [
      {
        url: `/api/sessions/${sessionId}/queued-prompts/${firstMessageId}/resend`,
        method: 'POST',
      },
    ],
    refreshes: 1,
  })
})

it('discards an undelivered prompt and refreshes the conversation', async () => {
  const fetchMock = vi.fn<typeof fetch>(() =>
    Promise.resolve(Response.json({ ok: true })),
  )
  const { onRefresh, reached } = refreshSignal()
  vi.stubGlobal('fetch', fetchMock)
  renderHarness({ messageIds: [firstMessageId], onRefresh })

  await act(async () => {
    await userEvent.click(getButton('discard'))
    await reached
  })

  expect(basicActionSnapshot(fetchMock, onRefresh)).toEqual({
    requests: [
      {
        url: `/api/sessions/${sessionId}/queued-prompts/${firstMessageId}/discard`,
        method: 'POST',
      },
    ],
    refreshes: 1,
  })
})

it('waits for a resumed session before resending', async () => {
  let actionPolls = 0
  const fetchMock = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.endsWith('/actions')) {
      actionPolls += 1
      return Promise.resolve(
        actionPolls === 1 ? actionsResponse('pending') : actionsResponse(),
      )
    }
    return Promise.resolve(
      Response.json({ ok: true, queuedPromptId: 'fixture-replacement-id' }),
    )
  })
  const onAction = vi.fn(() => Promise.resolve(true))
  const { onRefresh, reached } = refreshSignal()
  vi.stubGlobal('fetch', fetchMock)
  renderHarness({
    messageIds: [firstMessageId],
    ended: true,
    onAction,
    onRefresh,
  })

  await act(async () => {
    await userEvent.click(getButton('resend'))
    await reached
  })

  expect(resumeActionSnapshot(fetchMock, onRefresh, onAction)).toEqual({
    actions: [['resume']],
    requests: [
      {
        url: `/api/sessions/${sessionId}/actions`,
        method: 'GET',
      },
      {
        url: `/api/sessions/${sessionId}/actions`,
        method: 'GET',
      },
      {
        url: `/api/sessions/${sessionId}/queued-prompts/${firstMessageId}/resend`,
        method: 'POST',
      },
    ],
    refreshes: 1,
  })
})

it('continues after one resend fails and keeps the failed message available', async () => {
  const fetchMock = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    return Promise.resolve(
      url.endsWith(`/${secondMessageId}/resend`)
        ? Response.json({ error: 'attachment unavailable' }, { status: 409 })
        : Response.json({ ok: true, queuedPromptId: 'fixture-replacement-id' }),
    )
  })
  const { onRefresh, reached } = refreshSignal()
  vi.stubGlobal('fetch', fetchMock)
  renderHarness({
    messageIds: [firstMessageId, secondMessageId],
    onRefresh,
  })

  await act(async () => {
    await userEvent.click(getButton('resend'))
    await reached
  })

  expect(partialFailureSnapshot(fetchMock, onRefresh)).toEqual({
    requests: [
      {
        url: `/api/sessions/${sessionId}/queued-prompts/${firstMessageId}/resend`,
        method: 'POST',
      },
      {
        url: `/api/sessions/${sessionId}/queued-prompts/${secondMessageId}/resend`,
        method: 'POST',
      },
    ],
    busy: 'idle',
    error: '1 of 2 messages failed: attachment unavailable',
    refreshes: 1,
  })
})

it('does not resend when the session resume action fails', async () => {
  const fetchMock = vi.fn<typeof fetch>(() =>
    Promise.resolve(Response.json({ ok: true })),
  )
  const onAction = vi.fn(() => Promise.resolve(false))
  const { onRefresh, reached } = refreshSignal()
  vi.stubGlobal('fetch', fetchMock)
  renderHarness({
    messageIds: [firstMessageId],
    ended: true,
    onAction,
    onRefresh,
  })

  await act(async () => {
    await userEvent.click(getButton('resend'))
    await reached
  })

  expect(resumeRejectionSnapshot(fetchMock, onRefresh, onAction)).toEqual({
    actions: [['resume']],
    requests: [],
    busy: 'idle',
    error: 'The session could not be resumed.',
    refreshes: 1,
  })
})
