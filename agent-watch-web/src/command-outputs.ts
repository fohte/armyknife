import { Result } from 'neverthrow'

type OutputUpdate = { runId: string; output: string }

type Feed = {
  source: EventSource
  outputs: Map<string, string>
  listeners: Set<() => void>
}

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

// A lost connection is left to EventSource, with the output still shown.
function openFeed(sessionId: string): Feed {
  const feed: Feed = {
    source: new EventSource(
      `/api/sessions/${encodeURIComponent(sessionId)}/commands/output/events`,
    ),
    outputs: new Map(),
    listeners: new Set(),
  }
  feed.source.addEventListener('message', (event: MessageEvent<string>) => {
    const update = parseJson(event.data)
    if (update.isErr() || !isOutputUpdate(update.value)) return
    feed.outputs.set(update.value.runId, update.value.output)
    for (const listener of feed.listeners) listener()
  })
  return feed
}

/** Stays connected to the output of a session until the returned function is called. */
export function watchCommandOutputs(sessionId: string, listener: () => void) {
  const feed = feeds.get(sessionId) ?? openFeed(sessionId)
  feeds.set(sessionId, feed)
  feed.listeners.add(listener)
  return () => {
    feed.listeners.delete(listener)
    if (feed.listeners.size > 0) return
    feed.source.close()
    feeds.delete(sessionId)
  }
}

export function commandOutput(sessionId: string, runId: string) {
  return feeds.get(sessionId)?.outputs.get(runId) ?? ''
}
