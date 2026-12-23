import { err, errAsync, ok, Result, ResultAsync } from 'neverthrow'

import { type AgentUsage, isAgentUsage } from '#agent-usage'
import { isRunningCommands, type RunningCommand } from '#command-runs'
import { createEventSourceReconnectScheduler } from '#session-feed/reconnect'
import {
  applySessionsFeedResponse,
  type CurrentSessions,
  isSessionsFeedResponse,
  type SessionsFeedResponse,
} from '#session-feed/sessions-response'
import {
  isPageVisible,
  type PageVisibilityTarget,
  subscribeToPageVisibility,
} from '#session-visibility'
import type { Session, SessionsResponse } from '#types'

export { isSession } from '#session-feed/sessions-response'

type SessionEventSource = {
  readyState: number
  addEventListener: (type: string, listener: EventListener) => void
  removeEventListener: (type: string, listener: EventListener) => void
  close: () => void
}

const EVENT_SOURCE_CLOSED = 2

type SessionFeedDependencies = {
  fetcher?: typeof fetch
  createEventSource?: (url: string) => SessionEventSource
  reconnectRetryDelayMs?: number
  initialServerVersion?: string | null
  onUpdateAvailable?: (version: string | null) => void
  onUsage?: (usage: AgentUsage) => void
  onUsageError?: () => void
  onReviewDocumentsChange?: () => void
  onCommandRuns?: (runs: RunningCommand[]) => void
  visibilityTarget?: PageVisibilityTarget
}

const SERVER_VERSION_PLACEHOLDER = '__AGENT_WATCH_SERVER_VERSION__'

function readInitialServerVersion() {
  if (typeof document === 'undefined') {
    return null
  }
  const version = document.querySelector<HTMLMetaElement>(
    'meta[name="server-version"]',
  )?.content
  return version === SERVER_VERSION_PLACEHOLDER ? null : (version ?? null)
}

function toSessionFeedError(error: unknown) {
  return error instanceof Error
    ? error
    : new Error('Session request failed', { cause: error })
}

function fetchSessions(
  fetcher: typeof fetch,
  token: string | null,
): ResultAsync<SessionsFeedResponse, Error> {
  const url =
    token === null
      ? '/api/sessions'
      : `/api/sessions?since=${encodeURIComponent(token)}`

  return ResultAsync.fromPromise(fetcher(url), toSessionFeedError)
    .andThen((response): ResultAsync<unknown, Error> =>
      response.ok
        ? ResultAsync.fromPromise(response.json(), toSessionFeedError)
        : errAsync(new Error('Session request failed')),
    )
    .andThen((body) =>
      isSessionsFeedResponse(body)
        ? ok(body)
        : err(new Error('Session response is invalid')),
    )
}

export function startSessionFeed(
  onSessions: (
    response: SessionsResponse,
    changedSessionIds: readonly string[],
    changedSessions: readonly Session[],
    removedSessionIds: readonly string[],
  ) => void,
  onError: (message: string | null) => void,
  {
    fetcher = fetch,
    createEventSource = (url) => new EventSource(url),
    reconnectRetryDelayMs = 2_000,
    initialServerVersion = readInitialServerVersion(),
    onUpdateAvailable,
    onUsage,
    onUsageError,
    onReviewDocumentsChange,
    onCommandRuns,
    visibilityTarget = typeof document === 'undefined' ? undefined : document,
  }: SessionFeedDependencies = {},
) {
  let active = true
  let visible = isPageVisible(visibilityTarget)
  let requestPending = false
  let refreshQueued = false
  let requestError = false
  let streamError = false
  let currentSessions: CurrentSessions | null = null
  let eventSource: SessionEventSource | null = null

  const reportStatus = () => {
    if (requestError) {
      onError('Unable to load sessions. Waiting for a stream update…')
    } else if (streamError) {
      onError('Connection lost. Reconnecting…')
    } else {
      onError(null)
    }
  }

  const reportRequestError = () => {
    if (active && visible) {
      requestError = true
      reportStatus()
    }
  }

  const runRefresh = () => {
    refreshQueued = false

    void fetchSessions(fetcher, currentSessions?.token ?? null)
      .match(
        (body) => {
          if (active) {
            const previousSessionIds =
              currentSessions?.response.sessions.map((session) => session.id) ??
              []
            const applied = applySessionsFeedResponse(body, currentSessions)
            if (applied.isErr()) {
              reportRequestError()
              return
            }

            currentSessions = applied.value
            let changedSessionIds: string[]
            let changedSessions: readonly Session[]
            let removedSessionIds: readonly string[]
            if (body.mode === 'full') {
              const currentSessionIds = new Set(
                body.sessions.map((session) => session.id),
              )
              changedSessions = body.sessions
              removedSessionIds = previousSessionIds.filter(
                (id) => !currentSessionIds.has(id),
              )
              changedSessionIds = [
                ...new Set([
                  ...previousSessionIds,
                  ...body.sessions.map((session) => session.id),
                ]),
              ]
            } else {
              changedSessions = body.updatedSessions
              removedSessionIds = body.removedSessionIds
              changedSessionIds = [
                ...new Set([
                  ...body.updatedSessions.map((session) => session.id),
                  ...body.removedSessionIds,
                ]),
              ]
            }
            onSessions(
              currentSessions.response,
              changedSessionIds,
              changedSessions,
              removedSessionIds,
            )
            requestError = false
            reportStatus()
          }
        },
        () => {
          reportRequestError()
        },
      )
      .then(() => {
        if (!active) {
          requestPending = false
        } else if (refreshQueued) {
          runRefresh()
        } else {
          requestPending = false
        }
      })
  }

  const refresh = () => {
    if (!active || !visible) {
      return
    }
    refreshQueued = true
    if (!requestPending) {
      requestPending = true
      runRefresh()
    }
  }

  const onSessionsEvent: EventListener = () => {
    refresh()
  }
  const onConnectionError: EventListener = () => {
    if (!active || !visible) {
      return
    }
    streamError = true
    reportStatus()
    if (eventSource?.readyState === EVENT_SOURCE_CLOSED) {
      stopEventSource()
      reconnectScheduler.schedule()
    }
  }
  const onServerVersion: EventListener = (event) => {
    if (!active || !visible) {
      return
    }
    const version = 'data' in event ? event.data : null
    if (typeof version !== 'string' || version.length === 0) {
      return
    }
    onUpdateAvailable?.(
      initialServerVersion !== null && initialServerVersion !== version
        ? version
        : null,
    )
  }
  const onUsageEvent: EventListener = (event) => {
    if (!active || !visible) {
      return
    }
    const data = 'data' in event ? event.data : null
    const parsed =
      typeof data === 'string'
        ? Result.fromThrowable(
            () => JSON.parse(data) as unknown,
            toSessionFeedError,
          )()
        : err(new Error('Usage event is invalid'))

    parsed.match(
      (value) => {
        if (isAgentUsage(value)) {
          onUsage?.(value)
        } else {
          onUsageError?.()
        }
      },
      () => onUsageError?.(),
    )
  }
  const onUsageErrorEvent: EventListener = () => {
    if (active && visible) {
      onUsageError?.()
    }
  }
  const onReviewDocumentsEvent: EventListener = () => {
    if (active && visible) onReviewDocumentsChange?.()
  }
  const onCommandRunsEvent: EventListener = (event) => {
    if (!active || !visible) return
    const data = 'data' in event ? event.data : null
    if (typeof data !== 'string') return
    Result.fromThrowable(
      () => JSON.parse(data) as unknown,
      toSessionFeedError,
    )().match(
      (runs) => {
        if (isRunningCommands(runs)) onCommandRuns?.(runs)
      },
      // An invalid list is dropped; the next one replaces it anyway.
      () => undefined,
    )
  }
  const onConnectionOpen: EventListener = () => {
    if (!active || !visible) {
      return
    }
    streamError = false
    reconnectScheduler.reset()
    reportStatus()
    refresh()
  }

  const startEventSource = () => {
    if (!active || !visible || eventSource !== null) {
      return
    }
    eventSource = createEventSource('/api/events')
    eventSource.addEventListener('sessions', onSessionsEvent)
    eventSource.addEventListener('version', onServerVersion)
    eventSource.addEventListener('usage', onUsageEvent)
    eventSource.addEventListener('usage-error', onUsageErrorEvent)
    eventSource.addEventListener('review-documents', onReviewDocumentsEvent)
    eventSource.addEventListener('command-runs', onCommandRunsEvent)
    eventSource.addEventListener('error', onConnectionError)
    eventSource.addEventListener('open', onConnectionOpen)
  }

  const reconnectScheduler = createEventSourceReconnectScheduler(
    reconnectRetryDelayMs,
    startEventSource,
  )

  const stopEventSource = () => {
    if (eventSource === null) {
      return
    }
    eventSource.removeEventListener('sessions', onSessionsEvent)
    eventSource.removeEventListener('version', onServerVersion)
    eventSource.removeEventListener('usage', onUsageEvent)
    eventSource.removeEventListener('usage-error', onUsageErrorEvent)
    eventSource.removeEventListener('review-documents', onReviewDocumentsEvent)
    eventSource.removeEventListener('command-runs', onCommandRunsEvent)
    eventSource.removeEventListener('error', onConnectionError)
    eventSource.removeEventListener('open', onConnectionOpen)
    eventSource.close()
    eventSource = null
  }

  const onVisibilityChange = (nextVisible: boolean) => {
    if (!active || nextVisible === visible) {
      return
    }

    visible = nextVisible
    if (!visible) {
      refreshQueued = false
      reconnectScheduler.clear()
      requestError = false
      streamError = false
      reportStatus()
      stopEventSource()
      return
    }

    startEventSource()
  }

  const unsubscribeVisibility = subscribeToPageVisibility(
    visibilityTarget,
    onVisibilityChange,
  )
  if (visible) {
    startEventSource()
    refresh()
  }

  return () => {
    active = false
    reconnectScheduler.clear()
    unsubscribeVisibility()
    stopEventSource()
  }
}
