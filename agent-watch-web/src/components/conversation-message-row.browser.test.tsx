import '#index.css'

import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { ConversationMessageRow } from '#components/conversation-message-row'
import type { ChatItem, UntilDoneResult } from '#types'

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
    '<article class="chat-assistant-message"><div class="message-actions" data-mobile="true"><div class="markdown-message"><p><span class="markdown-image-unavailable">表示できません: /tmp/fixture.png</span></p></div><div aria-label="Message actions" aria-hidden="true" class="message-actions-toolbar" role="group"><button aria-label="Copy text" title="Copy text" tabindex="-1" type="button"><svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="lucide lucide-copy" aria-hidden="true"><rect width="14" height="14" x="8" y="8" rx="2" ry="2"></rect><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"></path></svg><span>Copy text</span></button></div></div></article>',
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
      toolbarVisible: true,
      firstLineFillsColumn: true,
      toolbarOverlapsFirstLine: false,
      toolbarOverlapsPreviousMessage: false,
      paddingTop: '8px',
      marginTop: '-8px',
    },
  ])
})

it('keeps a phone assistant message in place when its copy menu opens', () => {
  container.style.width = '360px'
  const message: ChatItem = {
    type: 'assistant',
    id: 'message-fixture',
    text: 'A message remains readable when its available width is stable. '.repeat(
      5,
    ),
  }
  act(() => root?.render(renderMessage(message, false, true)))

  const body = container.querySelector<HTMLElement>('.markdown-message')
  if (body === null) throw new Error('Expected an assistant message body')
  const bodyBefore = body.getBoundingClientRect()
  act(() => root?.render(renderMessage(message, true, true)))

  const bodyAfter = body.getBoundingClientRect()
  const messageActions =
    container.querySelector<HTMLElement>('.message-actions')
  const actual = JSON.stringify([
    messageActions?.dataset['menuOpen'] ?? null,
    bodyAfter.top - bodyBefore.top,
    bodyAfter.width - bodyBefore.width,
    bodyAfter.height - bodyBefore.height,
  ])
  expect(actual).toEqual(JSON.stringify(['true', 0, 0, 0]))
})

it('keeps generic event times smaller than until-done divider times', () => {
  const timestamp = '2026-06-01T12:00:00Z'
  const result: UntilDoneResult = {
    outcome: 'resumed',
    taskId: 'fixture-wait-task',
    targets: [
      {
        id: 'https://example.test/fixture-org/repo/pull/733',
        kind: 'github_pull_request',
        reference: 'https://example.test/fixture-org/repo/pull/733',
        title: 'Update the fictional retry policy',
        url: 'https://example.test/fixture-org/repo/pull/733',
        state: 'resolved',
      },
    ],
    occurredAt: timestamp,
  }

  act(() => {
    root?.render(
      <>
        {renderMessage({
          type: 'event',
          kind: 'hook',
          text: 'A fictional hook event occurred.',
          failed: false,
          timestamp,
        })}
        {renderMessage({
          type: 'event',
          kind: 'armyknife',
          text: 'The fictional pull request was merged.',
          failed: false,
          timestamp,
          untilDoneResult: result,
        })}
      </>,
    )
  })

  const actual = Array.from(
    container.querySelectorAll<HTMLElement>('.chat-event'),
  ).map((event) => {
    const time = event.querySelector('time')
    return {
      untilDone: event.dataset['untilDone'] ?? null,
      fontSize: time === null ? null : getComputedStyle(time).fontSize,
    }
  })

  expect(actual).toEqual([
    { untilDone: null, fontSize: '10px' },
    { untilDone: 'true', fontSize: '11px' },
  ])
})
