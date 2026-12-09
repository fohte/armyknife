import { useEffect } from 'react'

const TRANSCRIPT_REFRESH_DEBOUNCE_MS = 100
const INITIAL_RECONNECT_DELAY_MS = 1_000
const MAX_RECONNECT_DELAY_MS = 30_000

export function useTranscriptEventRefresh(
  sessionId: string,
  onTranscriptChange: () => void,
) {
  useEffect(() => {
    let eventSource: EventSource | null = null
    let refreshTimeout: number | null = null
    let reconnectTimeout: number | null = null
    let reconnectDelay = INITIAL_RECONNECT_DELAY_MS

    const clearRefreshTimeout = () => {
      if (refreshTimeout === null) return
      window.clearTimeout(refreshTimeout)
      refreshTimeout = null
    }
    const closeEventSource = () => {
      if (eventSource === null) return
      eventSource.removeEventListener('message', onTranscriptMessage)
      eventSource.removeEventListener('open', onConnectionOpen)
      eventSource.removeEventListener('error', onConnectionError)
      eventSource.close()
      eventSource = null
    }
    const scheduleReconnect = () => {
      if (document.visibilityState !== 'visible' || reconnectTimeout !== null) {
        return
      }
      const delay = reconnectDelay
      reconnectDelay = Math.min(reconnectDelay * 2, MAX_RECONNECT_DELAY_MS)
      reconnectTimeout = window.setTimeout(() => {
        reconnectTimeout = null
        connect()
      }, delay)
    }
    const onTranscriptMessage = () => {
      clearRefreshTimeout()
      refreshTimeout = window.setTimeout(() => {
        refreshTimeout = null
        onTranscriptChange()
      }, TRANSCRIPT_REFRESH_DEBOUNCE_MS)
    }
    const onConnectionOpen = () => {
      reconnectDelay = INITIAL_RECONNECT_DELAY_MS
    }
    const onConnectionError = (event: Event) => {
      const source = event.currentTarget
      if (
        !(source instanceof EventSource) ||
        source.readyState !== EventSource.CLOSED ||
        eventSource !== source
      ) {
        return
      }
      closeEventSource()
      scheduleReconnect()
    }
    const connect = () => {
      if (document.visibilityState !== 'visible' || eventSource !== null) return
      const source = new EventSource(
        `/api/sessions/${encodeURIComponent(sessionId)}/messages/events`,
      )
      eventSource = source
      source.addEventListener('message', onTranscriptMessage)
      source.addEventListener('open', onConnectionOpen)
      source.addEventListener('error', onConnectionError)
    }
    const onVisibilityChange = () => {
      if (document.visibilityState === 'visible') {
        connect()
        return
      }
      clearRefreshTimeout()
      if (reconnectTimeout !== null) {
        window.clearTimeout(reconnectTimeout)
        reconnectTimeout = null
      }
      closeEventSource()
    }

    document.addEventListener('visibilitychange', onVisibilityChange)
    connect()
    return () => {
      document.removeEventListener('visibilitychange', onVisibilityChange)
      clearRefreshTimeout()
      if (reconnectTimeout !== null) window.clearTimeout(reconnectTimeout)
      closeEventSource()
    }
  }, [onTranscriptChange, sessionId])
}
