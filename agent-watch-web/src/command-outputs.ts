import { Result } from 'neverthrow'

type OutputUpdate = { runId: string; output: string }

type Feed = {
  outputs: Map<string, string>
  listeners: Set<() => void>
  close: () => void
}

const INITIAL_RECONNECT_DELAY_MS = 1_000
const MAX_RECONNECT_DELAY_MS = 30_000

// One connection for each session, however many commands show their output: a
// browser allows only a few at once over HTTP/1.1, and Cancel needs one.
const feeds = new Map<string, Feed>()

function isOutputUpdate(value: unknown): value is OutputUpdate {
  return (
    typeof value === 'object' &&
    value !== null &&
    'runId' in value &&
    typeof value.runId === 'string' &&
    'output' in value &&
    typeof value.output === 'string'
  )
}

const parseJson = Result.fromThrowable(
  (text: string) => JSON.parse(text) as unknown,
  (error: unknown) => error,
)

// The output stays shown while there is no connection.
function openFeed(sessionId: string): Feed {
  const outputs = new Map<string, string>()
  const listeners = new Set<() => void>()
  let reconnectDelay = INITIAL_RECONNECT_DELAY_MS
  let reconnectTimeout: ReturnType<typeof setTimeout> | undefined

  const connect = () => {
    const source = new EventSource(
      `/api/sessions/${encodeURIComponent(sessionId)}/commands/output/events`,
    )
    source.addEventListener('message', (event: MessageEvent<string>) => {
      const update = parseJson(event.data)
      if (update.isErr() || !isOutputUpdate(update.value)) return
      outputs.set(update.value.runId, update.value.output)
      for (const listener of listeners) listener()
    })
    source.addEventListener('open', () => {
      reconnectDelay = INITIAL_RECONNECT_DELAY_MS
    })
    // EventSource reconnects by itself after a lost connection, but not after a
    // response other than 200, such as the 502 of a proxy.
    source.addEventListener('error', () => {
      if (source.readyState !== EventSource.CLOSED) return
      reconnectTimeout = setTimeout(() => {
        current = connect()
      }, reconnectDelay)
      reconnectDelay = Math.min(reconnectDelay * 2, MAX_RECONNECT_DELAY_MS)
    })
    return source
  }
  let current = connect()

  return {
    outputs,
    listeners,
    close: () => {
      clearTimeout(reconnectTimeout)
      current.close()
    },
  }
}

/** Stays connected to the output of a session until the returned function is called. */
export function watchCommandOutputs(sessionId: string, listener: () => void) {
  const feed = feeds.get(sessionId) ?? openFeed(sessionId)
  feeds.set(sessionId, feed)
  feed.listeners.add(listener)
  return () => {
    feed.listeners.delete(listener)
    if (feed.listeners.size > 0) return
    feed.close()
    feeds.delete(sessionId)
  }
}

export function commandOutput(sessionId: string, runId: string) {
  return feeds.get(sessionId)?.outputs.get(runId) ?? ''
}
