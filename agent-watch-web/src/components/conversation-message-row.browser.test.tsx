import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { ConversationMessageRow } from '#components/conversation-message-row'

let container: HTMLDivElement
let root: Root | null = null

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
  vi.unstubAllGlobals()
})

it('omits an empty standalone thinking summary', () => {
  act(() => {
    root?.render(
      <ConversationMessageRow
        actions={null}
        actionsReady={false}
        isMobile
        message={{ type: 'thinking', text: '  ' }}
        pendingAction={null}
        openInTerminalStatus={null}
        onAction={() => Promise.resolve(false)}
        onOpenInTerminal={() => undefined}
        onSelectSession={() => undefined}
        sessionEngine="codex"
        sessions={[]}
      />,
    )
  })

  expect(container.innerHTML).toEqual('')
})

it('shows unavailable for an unmapped local image in an assistant reply', () => {
  act(() => {
    root?.render(
      <ConversationMessageRow
        actions={null}
        actionsReady={false}
        isMobile
        message={{
          type: 'assistant',
          text: '![fixture][sample-image]\n\n[sample-image]: </tmp/fixture.png>',
        }}
        pendingAction={null}
        openInTerminalStatus={null}
        onAction={() => Promise.resolve(false)}
        onOpenInTerminal={() => undefined}
        onSelectSession={() => undefined}
        sessionEngine="codex"
        sessions={[]}
      />,
    )
  })

  expect(container.innerHTML).toBe(
    '<article class="chat-assistant-message"><div class="message-actions" data-mobile="true"><div class="markdown-message"><p><span class="markdown-image-unavailable">表示できません: /tmp/fixture.png</span></p></div><div aria-label="Message actions" aria-hidden="true" class="message-actions-toolbar" role="group"><button aria-label="Copy text" title="Copy text" tabindex="-1" type="button"><svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="lucide lucide-copy" aria-hidden="true"><rect width="14" height="14" x="8" y="8" rx="2" ry="2"></rect><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"></path></svg><span>Copy text</span></button></div></div></article>',
  )
})
