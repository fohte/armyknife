import '#index.css'

import { act, type ComponentProps } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { AsyncActionFeedbackProvider } from '#async-action-feedback'
import { useSessionResume } from '#components/use-session-resume'
import { useUndeliveredPromptActions } from '#components/use-undelivered-prompt-actions'

const sessionId = 'fixture-session-id'
const firstMessageId = 'fixture-first-message-id'
const secondMessageId = 'fixture-second-message-id'
const thirdMessageId = 'fixture-third-message-id'

let container: HTMLDivElement
let root: Root | null = null

function ActionHarness({
  messageIds,
  secondGroupMessageIds,
  currentSessionId = sessionId,
  ended = false,
  onAction = () => Promise.resolve(true),
  onRefresh = () => Promise.resolve(),
}: {
  messageIds: readonly string[]
  secondGroupMessageIds?: readonly string[]
  currentSessionId?: string
  ended?: boolean
  onAction?: (action: string) => Promise<boolean>
  onRefresh?: () => Promise<void>
}) {
  const { resume } = useSessionResume(currentSessionId, ended, false, onAction)
  const actions = useUndeliveredPromptActions({
    sessionId: currentSessionId,
    sessionTitle: 'Fixture session',
    onResume: resume,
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
      {secondGroupMessageIds === undefined ? null : (
        <button
          data-testid="second-resend"
          onClick={() => {
            actions.resend(secondGroupMessageIds, true)
          }}
          type="button"
        >
          Resume and resend second group
        </button>
      )}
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
    root?.render(
      <AsyncActionFeedbackProvider>
        <ActionHarness {...props} />
      </AsyncActionFeedbackProvider>,
    )
  })
}

function unmountHarness() {
  if (root === null) return
  act(() => root?.unmount())
  root = null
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
  const url = input instanceof URL ? input : new URL(input.url)
  return `${url.pathname}${url.search}`
}

function requestSignal(input: RequestInfo | URL, init?: RequestInit) {
  return init?.signal ?? (input instanceof Request ? input.signal : undefined)
}

function requestSnapshot(fetchMock: ReturnType<typeof vi.fn<typeof fetch>>) {
  return fetchMock.mock.calls.map(([input, init]) => ({
    url: requestUrl(input),
    method: init?.method ?? (input instanceof Request ? input.method : 'GET'),
  }))
}

function compressedRequestSnapshot(
  fetchMock: ReturnType<typeof vi.fn<typeof fetch>>,
) {
  return requestSnapshot(fetchMock).reduce<
    Array<{ url: string; method: string; count: number }>
  >((requests, request) => {
    const previous = requests.at(-1)
    if (
      previous !== undefined &&
      previous.url === request.url &&
      previous.method === request.method
    ) {
      previous.count += 1
    } else {
      requests.push({ ...request, count: 1 })
    }
    return requests
  }, [])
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
    toast: actionToast(),
    refreshes: onRefresh.mock.calls.length,
  }
}

function recoverySnapshot(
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

function actionToast() {
  const toast = container.querySelector(
    '.async-action-toast-stack .async-action-item',
  )
  return toast === null
    ? null
    : {
        title: toast.querySelector('strong')?.textContent,
        error: toast.querySelector('.async-action-error')?.textContent,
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
    toast: actionToast(),
    refreshes: onRefresh.mock.calls.length,
  }
}

function resumeDeadlineSnapshot(
  fetchMock: ReturnType<typeof vi.fn<typeof fetch>>,
  onRefresh: ReturnType<typeof vi.fn>,
  onAction: ReturnType<typeof vi.fn>,
) {
  return {
    actions: onAction.mock.calls,
    requests: compressedRequestSnapshot(fetchMock),
    busy: container.querySelector('[data-testid="busy"]')?.textContent,
    error: container.querySelector('[data-testid="error"]')?.textContent,
    toast: actionToast(),
    refreshes: onRefresh.mock.calls.length,
  }
}

function sharedResumeSnapshot(
  fetchMock: ReturnType<typeof vi.fn<typeof fetch>>,
  onAction: ReturnType<typeof vi.fn>,
  refreshCount: number,
) {
  return {
    actions: onAction.mock.calls,
    requests: requestSnapshot(fetchMock),
    refreshes: refreshCount,
  }
}

function pollingCancellationSnapshot(
  fetchMock: ReturnType<typeof vi.fn<typeof fetch>>,
  pollSignal: AbortSignal | null | undefined,
  onRefresh: ReturnType<typeof vi.fn>,
) {
  return {
    requests: requestSnapshot(fetchMock),
    pollAborted: pollSignal?.aborted,
    refreshes: onRefresh.mock.calls.length,
  }
}

function actionsResponse(startup?: 'pending') {
  const body = {
    message: true,
    answerQuestion: true,
    ...(startup === undefined ? {} : { startup }),
    interrupt: true,
    openInTerminal: true,
    rewind: true,
  }
  return Object.assign(new Response(null), {
    json: () => Promise.resolve(body),
  })
}

function pendingPollFetch() {
  let notifyPollStarted: () => void = () => undefined
  const pollStarted = new Promise<void>((resolve) => {
    notifyPollStarted = resolve
  })
  let notifyPollAborted: () => void = () => undefined
  const pollAborted = new Promise<void>((resolve) => {
    notifyPollAborted = resolve
  })
  const fetchMock = vi.fn<typeof fetch>((input, init) => {
    if (!requestUrl(input).endsWith('/actions')) {
      return Promise.resolve(
        Response.json({ ok: true, queuedPromptId: 'fixture-replacement-id' }),
      )
    }
    notifyPollStarted()
    return new Promise((_resolve, reject) => {
      requestSignal(input, init)?.addEventListener(
        'abort',
        () => {
          notifyPollAborted()
          reject(new DOMException('Aborted', 'AbortError'))
        },
        { once: true },
      )
    })
  })
  return { fetchMock, pollAborted, pollStarted }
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
  vi.useRealTimers()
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

it('keeps recovery actions busy until the conversation refresh completes', async () => {
  const fetchMock = vi.fn<typeof fetch>(() =>
    Promise.resolve(
      Response.json({ ok: true, queuedPromptId: 'fixture-replacement-id' }),
    ),
  )
  let beginRefresh: () => void = () => undefined
  const refreshStarted = new Promise<void>((resolve) => {
    beginRefresh = resolve
  })
  let completeRefresh: () => void = () => undefined
  const refreshComplete = new Promise<void>((resolve) => {
    completeRefresh = resolve
  })
  const onRefresh = vi.fn(() => {
    beginRefresh()
    return refreshComplete
  })
  vi.stubGlobal('fetch', fetchMock)
  renderHarness({ messageIds: [firstMessageId], onRefresh })

  await act(async () => {
    await userEvent.click(getButton('resend'))
    await refreshStarted
  })
  const busyWhileRefreshing = container.querySelector(
    '[data-testid="busy"]',
  )?.textContent
  await act(async () => {
    completeRefresh()
    await refreshComplete
    await Promise.resolve()
  })

  const snapshot = () => ({
    busyWhileRefreshing,
    final: {
      ...basicActionSnapshot(fetchMock, onRefresh),
      busy: container.querySelector('[data-testid="busy"]')?.textContent,
    },
  })

  expect(snapshot()).toEqual({
    busyWhileRefreshing: 'resend',
    final: {
      requests: [
        {
          url: `/api/sessions/${sessionId}/queued-prompts/${firstMessageId}/resend`,
          method: 'POST',
        },
      ],
      refreshes: 1,
      busy: 'idle',
    },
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

it('reports a single-message resend failure in the band and toast', async () => {
  const fetchMock = vi.fn<typeof fetch>(() =>
    Promise.resolve(
      Response.json({ error: 'attachment unavailable' }, { status: 409 }),
    ),
  )
  const { onRefresh, reached } = refreshSignal()
  vi.stubGlobal('fetch', fetchMock)
  renderHarness({ messageIds: [firstMessageId], onRefresh })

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
    ],
    busy: 'idle',
    error: 'attachment unavailable',
    toast: {
      title: 'Undelivered message action failed',
      error: 'Resend failed for message 1 of 1: attachment unavailable',
    },
    refreshes: 1,
  })
})

it('does not apply a single resend failure position to a later group', async () => {
  const fetchMock = vi.fn<typeof fetch>(() =>
    Promise.resolve(
      Response.json({ error: 'attachment unavailable' }, { status: 409 }),
    ),
  )
  const { onRefresh, reached } = refreshSignal()
  vi.stubGlobal('fetch', fetchMock)
  renderHarness({ messageIds: [firstMessageId], onRefresh })

  await act(async () => {
    await userEvent.click(getButton('resend'))
    await reached
  })

  renderHarness({ messageIds: [firstMessageId, secondMessageId], onRefresh })

  expect(container.querySelector('[data-testid="error"]')?.textContent).toEqual(
    '1 of 2 messages failed: attachment unavailable',
  )
})

it('continues discarding later messages after one discard fails', async () => {
  const fetchMock = vi.fn<typeof fetch>((input) => {
    return Promise.resolve(
      requestUrl(input).endsWith(`/${firstMessageId}/discard`)
        ? Response.json({ error: 'attachment unavailable' }, { status: 409 })
        : Response.json({ ok: true }),
    )
  })
  const { onRefresh, reached } = refreshSignal()
  vi.stubGlobal('fetch', fetchMock)
  renderHarness({ messageIds: [firstMessageId, secondMessageId], onRefresh })

  await act(async () => {
    await userEvent.click(getButton('discard'))
    await reached
  })

  expect(partialFailureSnapshot(fetchMock, onRefresh)).toEqual({
    requests: [
      {
        url: `/api/sessions/${sessionId}/queued-prompts/${firstMessageId}/discard`,
        method: 'POST',
      },
      {
        url: `/api/sessions/${sessionId}/queued-prompts/${secondMessageId}/discard`,
        method: 'POST',
      },
    ],
    busy: 'idle',
    error: '1 of 2 messages failed: attachment unavailable',
    toast: {
      title: 'Undelivered message action failed',
      error: 'Discard failed: 1 of 2 messages failed: attachment unavailable',
    },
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

it('reports every message unsent when the first resend fails', async () => {
  const fetchMock = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    return Promise.resolve(
      url.endsWith(`/${firstMessageId}/resend`)
        ? Response.json({ error: 'attachment unavailable' }, { status: 409 })
        : Response.json({ ok: true, queuedPromptId: 'fixture-replacement-id' }),
    )
  })
  const { onRefresh, reached } = refreshSignal()
  vi.stubGlobal('fetch', fetchMock)
  renderHarness({
    messageIds: [firstMessageId, secondMessageId, thirdMessageId],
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
    ],
    busy: 'idle',
    error:
      'Resend stopped at message 1 of 3; 3 messages were not sent: attachment unavailable',
    toast: {
      title: 'Undelivered message action failed',
      error:
        'Resend stopped at message 1 of 3; 3 messages were not sent: attachment unavailable',
    },
    refreshes: 1,
  })
})

it('reports failed and unattempted messages when a resend stops mid-group', async () => {
  const fetchMock = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    if (url.endsWith(`/${firstMessageId}/resend`)) {
      return Promise.resolve(
        Response.json({ ok: true, queuedPromptId: 'fixture-replacement-id' }),
      )
    }
    return Promise.resolve(
      url.endsWith(`/${secondMessageId}/resend`)
        ? Response.json({ error: 'attachment unavailable' }, { status: 409 })
        : Response.json({ ok: true, queuedPromptId: 'fixture-replacement-id' }),
    )
  })
  const { onRefresh, reached } = refreshSignal()
  vi.stubGlobal('fetch', fetchMock)
  renderHarness({
    messageIds: [firstMessageId, secondMessageId, thirdMessageId],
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
    error:
      'Resend stopped at message 2 of 3; 2 messages were not sent: attachment unavailable',
    toast: {
      title: 'Undelivered message action failed',
      error:
        'Resend stopped at message 2 of 3; 2 messages were not sent: attachment unavailable',
    },
    refreshes: 1,
  })
})

it('discards the full undelivered group after a resend failure', async () => {
  const fetchMock = vi.fn<typeof fetch>((input) => {
    const url = requestUrl(input)
    return Promise.resolve(
      url.endsWith(`/${firstMessageId}/resend`)
        ? Response.json({ error: 'attachment unavailable' }, { status: 409 })
        : Response.json({ ok: true, queuedPromptId: 'fixture-replacement-id' }),
    )
  })
  let refreshCount = 0
  let completeFirstRefresh: () => void = () => undefined
  const firstRefresh = new Promise<void>((resolve) => {
    completeFirstRefresh = resolve
  })
  let completeSecondRefresh: () => void = () => undefined
  const secondRefresh = new Promise<void>((resolve) => {
    completeSecondRefresh = resolve
  })
  const onRefresh = vi.fn(() => {
    refreshCount += 1
    if (refreshCount === 1) completeFirstRefresh()
    if (refreshCount === 2) completeSecondRefresh()
    return Promise.resolve()
  })
  vi.stubGlobal('fetch', fetchMock)
  renderHarness({ messageIds: [firstMessageId, secondMessageId], onRefresh })

  await act(async () => {
    await userEvent.click(getButton('resend'))
    await firstRefresh
  })
  await act(async () => {
    await userEvent.click(getButton('discard'))
    await secondRefresh
  })

  expect(recoverySnapshot(fetchMock, onRefresh)).toEqual({
    requests: [
      {
        url: `/api/sessions/${sessionId}/queued-prompts/${firstMessageId}/resend`,
        method: 'POST',
      },
      {
        url: `/api/sessions/${sessionId}/queued-prompts/${firstMessageId}/discard`,
        method: 'POST',
      },
      {
        url: `/api/sessions/${sessionId}/queued-prompts/${secondMessageId}/discard`,
        method: 'POST',
      },
    ],
    busy: 'idle',
    error: '',
    refreshes: 2,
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
    toast: {
      title: 'Undelivered message action failed',
      error: 'Resume and resend failed: The session could not be resumed.',
    },
    refreshes: 1,
  })
})

it('releases the message action when the session resume request stalls', async () => {
  vi.useFakeTimers()
  const fetchMock = vi.fn<typeof fetch>()
  const onAction = vi.fn(() => new Promise<boolean>(() => undefined))
  const { onRefresh, reached } = refreshSignal()
  vi.stubGlobal('fetch', fetchMock)
  renderHarness({
    messageIds: [firstMessageId],
    ended: true,
    onAction,
    onRefresh,
  })

  act(() => {
    getButton('resend').click()
  })
  await act(async () => {
    await vi.advanceTimersByTimeAsync(35_000)
    await reached
  })

  expect(resumeRejectionSnapshot(fetchMock, onRefresh, onAction)).toEqual({
    actions: [['resume']],
    requests: [],
    busy: 'idle',
    error: 'The session could not be resumed.',
    toast: {
      title: 'Undelivered message action failed',
      error: 'Resume and resend failed: The session could not be resumed.',
    },
    refreshes: 1,
  })
})

it('uses one deadline for resuming and waiting for the session', async () => {
  vi.useFakeTimers()
  const fetchMock = vi.fn<typeof fetch>((input) =>
    Promise.resolve(
      requestUrl(input).endsWith('/actions')
        ? actionsResponse('pending')
        : Response.json({ ok: true, queuedPromptId: 'fixture-replacement-id' }),
    ),
  )
  const onAction = vi.fn(() => {
    return new Promise<boolean>((resolve) => {
      window.setTimeout(() => {
        resolve(true)
      }, 20_000)
    })
  })
  const onRefresh = vi.fn(() => Promise.resolve())
  vi.stubGlobal('fetch', fetchMock)
  renderHarness({
    messageIds: [firstMessageId],
    ended: true,
    onAction,
    onRefresh,
  })

  act(() => {
    getButton('resend').click()
  })
  await act(async () => {
    await vi.advanceTimersByTimeAsync(20_000)
  })
  await act(async () => {
    await vi.advanceTimersByTimeAsync(15_000)
  })

  expect(resumeDeadlineSnapshot(fetchMock, onRefresh, onAction)).toEqual({
    actions: [['resume']],
    requests: [
      {
        url: `/api/sessions/${sessionId}/actions`,
        method: 'GET',
        count: 60,
      },
    ],
    busy: 'idle',
    error: 'The session did not resume in time.',
    toast: {
      title: 'Undelivered message action failed',
      error: 'Resume and resend failed: The session did not resume in time.',
    },
    refreshes: 1,
  })
})

it('shares one resume while separate undelivered groups are submitted', async () => {
  let resolveResume: (success: boolean) => void = () => undefined
  const resumeResult = new Promise<boolean>((resolve) => {
    resolveResume = resolve
  })
  const onAction = vi.fn(() => resumeResult)
  let refreshCount = 0
  let finishRefresh: () => void = () => undefined
  const refreshed = new Promise<void>((resolve) => {
    finishRefresh = resolve
  })
  const onRefresh = vi.fn(() => {
    refreshCount += 1
    if (refreshCount === 2) finishRefresh()
    return Promise.resolve()
  })
  const fetchMock = vi.fn<typeof fetch>((input) => {
    return Promise.resolve(
      requestUrl(input).endsWith('/actions')
        ? actionsResponse()
        : Response.json({ ok: true, queuedPromptId: 'fixture-replacement-id' }),
    )
  })
  vi.stubGlobal('fetch', fetchMock)
  renderHarness({
    messageIds: [firstMessageId],
    secondGroupMessageIds: [secondMessageId],
    ended: true,
    onAction,
    onRefresh,
  })

  await act(async () => {
    await userEvent.click(getButton('resend'))
    await userEvent.click(getButton('second-resend'))
  })
  resolveResume(true)
  await act(async () => {
    await refreshed
  })

  expect(sharedResumeSnapshot(fetchMock, onAction, refreshCount)).toEqual({
    actions: [['resume']],
    requests: [
      { url: `/api/sessions/${sessionId}/actions`, method: 'GET' },
      { url: `/api/sessions/${sessionId}/actions`, method: 'GET' },
      {
        url: `/api/sessions/${sessionId}/queued-prompts/${firstMessageId}/resend`,
        method: 'POST',
      },
      {
        url: `/api/sessions/${sessionId}/queued-prompts/${secondMessageId}/resend`,
        method: 'POST',
      },
    ],
    refreshes: 2,
  })
})

it('aborts session polling on unmount before it resends', async () => {
  const pendingPoll = pendingPollFetch()
  const onRefresh = vi.fn(() => Promise.resolve())
  vi.stubGlobal('fetch', pendingPoll.fetchMock)
  renderHarness({ messageIds: [firstMessageId], ended: true, onRefresh })

  await act(async () => {
    await userEvent.click(getButton('resend'))
    await pendingPoll.pollStarted
  })
  const pollRequest = pendingPoll.fetchMock.mock.calls[0]
  const pollSignal =
    pollRequest === undefined
      ? undefined
      : requestSignal(pollRequest[0], pollRequest[1])
  await act(async () => {
    unmountHarness()
    await pendingPoll.pollAborted
  })

  expect(
    pollingCancellationSnapshot(pendingPoll.fetchMock, pollSignal, onRefresh),
  ).toEqual({
    requests: [{ url: `/api/sessions/${sessionId}/actions`, method: 'GET' }],
    pollAborted: true,
    refreshes: 0,
  })
})

it('aborts session polling when the selected session changes', async () => {
  const pendingPoll = pendingPollFetch()
  const onRefresh = vi.fn(() => Promise.resolve())
  vi.stubGlobal('fetch', pendingPoll.fetchMock)
  renderHarness({ messageIds: [firstMessageId], ended: true, onRefresh })

  await act(async () => {
    await userEvent.click(getButton('resend'))
    await pendingPoll.pollStarted
  })
  const pollRequest = pendingPoll.fetchMock.mock.calls[0]
  const pollSignal =
    pollRequest === undefined
      ? undefined
      : requestSignal(pollRequest[0], pollRequest[1])
  renderHarness({
    messageIds: [firstMessageId],
    currentSessionId: 'fixture-next-session',
    onRefresh,
  })
  await act(async () => {
    await pendingPoll.pollAborted
  })

  expect(
    pollingCancellationSnapshot(pendingPoll.fetchMock, pollSignal, onRefresh),
  ).toEqual({
    requests: [{ url: `/api/sessions/${sessionId}/actions`, method: 'GET' }],
    pollAborted: true,
    refreshes: 0,
  })
})
