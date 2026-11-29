import '#index.css'

import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { ConversationMessageRow } from '#components/conversation-message-row'
import type { ChatItem } from '#types'

let container: HTMLDivElement
let root: Root | null = null

const longMessageText =
  'Fictional sample wording fills the conversation row without hiding any characters. '.repeat(
    4,
  )

function renderMessage(
  message: ChatItem,
  messageActionsOpen = false,
  isMobile = false,
) {
  return (
    <ConversationMessageRow
      actions={null}
      actionsReady={false}
      isMobile={isMobile}
      message={message}
      messageActionsOpen={messageActionsOpen}
      pendingAction={null}
      openInTerminalStatus={null}
      onAction={() => Promise.resolve(false)}
      onOpenInTerminal={() => undefined}
      onSelectSession={() => undefined}
      sessionEngine="claude"
      sessionId="session-fixture"
      sessions={[]}
    />
  )
}

function textRect(element: Element) {
  const range = document.createRange()
  range.selectNodeContents(element)
  return range.getClientRects().item(0)
}

function rectanglesOverlap(first: DOMRect, second: DOMRect) {
  return (
    first.left < second.right &&
    first.right > second.left &&
    first.top < second.bottom &&
    first.bottom > second.top
  )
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
    '<article class="chat-assistant-message"><div class="message-actions" data-mobile="true"><div class="markdown-message"><p><span class="markdown-image-unavailable">表示できません: /tmp/fixture.png</span></p></div></div></article>',
  )
})

it('keeps desktop toolbars clear of long first lines and previous messages', () => {
  container.style.width = '672px'
  act(() => {
    root?.render(
      <div style={{ display: 'flex', flexDirection: 'column', gap: '32px' }}>
        <div
          className="conversation-scroll"
          style={{ display: 'flex', flexDirection: 'column', gap: '14px' }}
        >
          <p style={{ margin: 0 }}>Previous fictional message text.</p>
          {renderMessage({ type: 'assistant', text: longMessageText }, true)}
        </div>
        <div
          className="conversation-scroll"
          style={{ display: 'flex', flexDirection: 'column', gap: '14px' }}
        >
          <p style={{ margin: 0 }}>Previous fictional message text.</p>
          {renderMessage({ type: 'user', text: longMessageText }, true)}
        </div>
        <div
          className="conversation-scroll"
          style={{ display: 'flex', flexDirection: 'column', gap: '14px' }}
        >
          <p style={{ margin: 0 }}>Previous fictional message text.</p>
          {renderMessage(
            { type: 'assistant', text: longMessageText },
            true,
            true,
          )}
        </div>
      </div>,
    )
  })

  const actual = Array.from(
    container.querySelectorAll<HTMLElement>(
      '.chat-assistant-message, .chat-user-group',
    ),
  ).map((message) => {
    const toolbar = message.querySelector<HTMLElement>(
      '.message-actions-toolbar',
    )
    const actions = message.querySelector<HTMLElement>('.message-actions')
    const firstLine = message.querySelector(
      '.chat-user-message p, .markdown-message p',
    )
    const previousLine = message.previousElementSibling
    const toolbarRect = toolbar?.getBoundingClientRect()
    const lineRect = firstLine === null ? null : textRect(firstLine)
    const previousTextRect =
      previousLine === null ? null : textRect(previousLine)
    const messageRect = message.getBoundingClientRect()

    return {
      toolbarVisible:
        toolbar !== null && getComputedStyle(toolbar).opacity === '1',
      firstLineFillsColumn:
        lineRect !== null && messageRect.right - lineRect.right < 100,
      toolbarOverlapsFirstLine:
        toolbarRect !== undefined &&
        lineRect !== null &&
        rectanglesOverlap(toolbarRect, lineRect),
      toolbarOverlapsPreviousMessage:
        toolbarRect !== undefined &&
        previousTextRect !== null &&
        rectanglesOverlap(toolbarRect, previousTextRect),
      paddingTop:
        actions === null ? 'missing' : getComputedStyle(actions).paddingTop,
      marginTop:
        actions === null ? 'missing' : getComputedStyle(actions).marginTop,
    }
  })

  expect(actual).toEqual([
    {
      toolbarVisible: true,
      firstLineFillsColumn: true,
      toolbarOverlapsFirstLine: false,
      toolbarOverlapsPreviousMessage: false,
      paddingTop: '14px',
      marginTop: '0px',
    },
    {
      toolbarVisible: true,
      firstLineFillsColumn: true,
      toolbarOverlapsFirstLine: false,
      toolbarOverlapsPreviousMessage: false,
      paddingTop: '4px',
      marginTop: '14px',
    },
    {
      toolbarVisible: false,
      firstLineFillsColumn: true,
      toolbarOverlapsFirstLine: false,
      toolbarOverlapsPreviousMessage: false,
      paddingTop: '0px',
      marginTop: '0px',
    },
  ])
})
