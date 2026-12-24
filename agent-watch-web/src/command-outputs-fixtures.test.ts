import { vi } from 'vitest'

class FakeOutputSource {
  static readonly CONNECTING = 0
  static readonly OPEN = 1
  static readonly CLOSED = 2

  closed = false
  readyState = FakeOutputSource.CONNECTING
  private listeners = new Map<string, (event: Event) => void>()

  constructor(readonly url: string) {}

  addEventListener(type: string, listener: (event: Event) => void) {
    this.listeners.set(type, listener)
  }

  close() {
    this.closed = true
    this.readyState = FakeOutputSource.CLOSED
  }

  open() {
    this.readyState = FakeOutputSource.OPEN
    this.listeners.get('open')?.(new Event('open'))
  }

  // A lost connection, which `EventSource` makes again by itself.
  drop() {
    this.readyState = FakeOutputSource.CONNECTING
    this.listeners.get('error')?.(new Event('error'))
  }

  // A response other than 200, after which `EventSource` gives up.
  refuse() {
    this.readyState = FakeOutputSource.CLOSED
    this.listeners.get('error')?.(new Event('error'))
  }

  receive(data: string) {
    this.listeners.get('message')?.(new MessageEvent('message', { data }))
  }

  send(runId: string, output: string) {
    this.receive(JSON.stringify({ runId, output }))
  }
}

/** Replaces `EventSource`, and returns the sources opened after the call. */
export function stubOutputSources() {
  const sources: FakeOutputSource[] = []
  vi.stubGlobal(
    'EventSource',
    class extends FakeOutputSource {
      constructor(url: string) {
        super(url)
        sources.push(this)
      }
    },
  )
  return sources
}
