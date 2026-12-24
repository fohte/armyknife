import { vi } from 'vitest'

class FakeOutputSource {
  closed = false
  private listener: (event: MessageEvent<string>) => void = () => undefined

  constructor(readonly url: string) {}

  addEventListener(
    _: 'message',
    listener: (event: MessageEvent<string>) => void,
  ) {
    this.listener = listener
  }

  close() {
    this.closed = true
  }

  receive(data: string) {
    this.listener(new MessageEvent('message', { data }))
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
