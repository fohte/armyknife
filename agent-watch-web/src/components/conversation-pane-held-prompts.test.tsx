import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { AsyncActionFeedbackProvider } from '#async-action-feedback'
import { ConversationPane } from '#components/conversation-pane'
import { SessionConversationCacheProvider } from '#components/session-conversation-cache'
import { clearSessionAttachments } from '#components/use-composer-message'
import { SessionOperationProvider } from '#session-operation-context'
import type { ChatItem, Session, SessionActions } from '#types'

const session: Session = {
  id: 'held-session',
  category: 'needs_action',
  isPaused: false,
  kind: null,
  title: 'Sample task',
  preview: null,
  elapsedSeconds: 0,
  unread: false,
  task: null,
  repo: 'example/service',
  project: 'sample project',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
  activityStatus: 'working',
}

const actions: SessionActions = {
  message: true,
  answerQuestion: false,
  permission: { approve: false, reject: false },
  interrupt: false,
  openInTerminal: true,
  rewind: false,
}

const heldMessage: ChatItem = {
  type: 'queued_user',
  content: [{ type: 'text', text: 'Held text' }],
  queuedPromptId: 'held-prompt',
  whenIdle: true,
}

class SilentEventSource {
  addEventListener() {}
  removeEventListener() {}
  close() {}
}

let container: HTMLDivElement
let root: Root | null = null

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  vi.stubGlobal('EventSource', SilentEventSource)
  window.localStorage.clear()
  container = document.createElement('div')
  document.body.append(container)
})

afterEach(() => {
  act(() => root?.unmount())
  root = null
  clearSessionAttachments(session.id)
  container.remove()
  vi.unstubAllGlobals()
})

function jsonResponse(body: unknown, status = 200) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  })
}

async function waitFor(condition: () => boolean) {
  const deadline = Date.now() + 1000
  while (!condition() && Date.now() < deadline) {
    await act(async () => {
      await new Promise((resolve) => window.setTimeout(resolve, 10))
    })
  }
}

function find(selector: string): Element {
  const element = document.querySelector(selector)
  if (element === null) throw new Error(`${selector} was not rendered`)
  return element
}

function replyField(): HTMLTextAreaElement {
  const field = document.querySelector('textarea')
  if (field === null) throw new Error('textarea was not rendered')
  return field
}

// Renders the conversation, with `respond` answering the POST requests. With
// `linked`, it opens on a link to an older range that holds those messages.
// Returns a function that replaces the pane, as reselecting the session does.
async function renderPane(
  messages: () => ChatItem[],
  respond: (url: string, body: unknown) => Response | Promise<Response>,
  shownSession: Session = session,
  linked?: ChatItem[],
) {
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>((input, init) => {
      const url = input instanceof Request ? input.url : String(input)
      if (init?.method === 'POST') {
        const body: unknown =
          typeof init.body === 'string' ? JSON.parse(init.body) : null
        return Promise.resolve(respond(url, body))
      }
      // The gap between the two ranges stays unread, so that both remain.
      if (url.includes('/messages?from=') && linked !== undefined) {
        return new Promise<Response>(() => undefined)
      }
      if (url.includes('/messages?')) {
        const around = url.includes('around=')
        const current = around && linked !== undefined ? linked : messages()
        const start = around || linked === undefined ? 0 : 10
        return Promise.resolve(
          jsonResponse({
            messages: current,
            backgroundTasks: [],
            start,
            total: linked === undefined ? current.length : 11,
            hasUnansweredProposal: false,
            activeQuestionIndex: null,
          }),
        )
      }
      return Promise.resolve(
        jsonResponse(url.endsWith('/actions') ? actions : {}),
      )
    }),
  )
  root = createRoot(container)
  const render = (paneKey: number) => {
    act(() =>
      root?.render(
        <AsyncActionFeedbackProvider>
          <SessionConversationCacheProvider>
            <SessionOperationProvider>
              <ConversationPane
                key={paneKey}
                session={shownSession}
                linkedMessage={
                  linked === undefined
                    ? null
                    : { id: 'linked', onConsumed: () => undefined }
                }
                shouldSkipSessionTreeFetch
                initialSessionTree={[]}
                refreshKey={0}
                sessionTreeRefreshKey={0}
                onSelectSession={() => undefined}
              />
            </SessionOperationProvider>
          </SessionConversationCacheProvider>
        </AsyncActionFeedbackProvider>,
      ),
    )
  }
  render(0)
  await waitFor(() => document.querySelector('textarea:enabled') !== null)
  return () => {
    render(1)
  }
}

const cancelledResponse = () =>
  jsonResponse({ ok: true, content: 'Held text', attachments: [] })

it('reloads the conversation opened while a Cancel was running', async () => {
  let held = [heldMessage]
  let resolveCancel: (response: Response) => void = () => undefined
  const cancel = new Promise<Response>((resolve) => {
    resolveCancel = resolve
  })
  const reopen = await renderPane(
    () => held,
    () => cancel,
  )
  await waitFor(() => document.querySelector('.chat-held-cancel') !== null)
  await act(async () => userEvent.click(find('.chat-held-cancel')))
  reopen()
  await waitFor(() => document.querySelector('.chat-held-cancel') !== null)

  held = []
  await act(async () => {
    resolveCancel(cancelledResponse())
    await cancel
  })
  await waitFor(() => document.querySelector('.chat-held-actions') === null)

  expect(document.querySelector('.chat-held-actions')).toBeNull()
})

it.each([
  {
    name: 'one message',
    ids: ['first'],
    reasons: [
      'The turn failed. This will be sent after the next turn finishes.',
    ],
  },
  {
    name: 'two messages',
    ids: ['first', 'second'],
    reasons: [
      null,
      'The turn failed. These 2 will be sent in order after the next turn finishes.',
    ],
  },
])(
  'says why $name of a failed turn is not sent yet',
  async ({ ids, reasons }) => {
    await renderPane(
      () =>
        ids.map((id) => ({
          ...heldMessage,
          queuedPromptId: id,
          turnFailed: true,
        })),
      cancelledResponse,
    )
    await waitFor(() => document.querySelector('.chat-held-failed') !== null)

    const shown = Array.from(
      document.querySelectorAll('.chat-user-group'),
      (group) => ({
        name: group.querySelector('.chat-from > span')?.textContent,
        reason: group.querySelector('.chat-held-failed')?.textContent ?? null,
      }),
    )
    expect(shown).toEqual(
      reasons.map((reason) => ({ name: 'You · Not sent yet', reason })),
    )
  },
)

it('cannot cancel again a cancelled message that is still shown', async () => {
  await renderPane(() => [heldMessage], cancelledResponse)
  await waitFor(() => document.querySelector('.chat-held-cancel') !== null)

  await act(async () => userEvent.click(find('.chat-held-cancel')))
  await waitFor(
    () => document.querySelector('.async-action-item--success') !== null,
  )

  const snapshot = () => ({
    draft: replyField().value,
    disabled: Array.from(
      document.querySelectorAll<HTMLButtonElement>('.chat-held-actions button'),
      (button) => button.disabled,
    ),
  })
  expect(snapshot()).toEqual({ draft: 'Held text', disabled: [true, true] })
})

it('restores a message once when a failed Cancel is retried after another', async () => {
  let cancelRequests = 0
  await renderPane(
    () => [heldMessage],
    () => {
      cancelRequests += 1
      return cancelRequests === 1
        ? jsonResponse({ error: 'connection lost' }, 500)
        : jsonResponse({
            ok: true,
            content: 'Held text',
            attachments: [
              { name: 'example-notes.txt', size: 4, data: window.btoa('note') },
            ],
          })
    },
  )
  await waitFor(() => document.querySelector('.chat-held-cancel') !== null)
  await act(async () => userEvent.click(find('.chat-held-cancel')))
  await waitFor(() => document.querySelector('.async-action-error') !== null)
  await act(async () => userEvent.click(find('.chat-held-cancel')))
  await waitFor(() => replyField().value !== '')

  await act(async () =>
    userEvent.click(
      find('.async-action-item--toast .async-action-controls button'),
    ),
  )
  const succeeded = () =>
    document.querySelectorAll('.async-action-item--success').length
  await waitFor(() => succeeded() === 2)

  const snapshot = () => ({
    succeeded: succeeded(),
    draft: replyField().value,
    attachments: Array.from(
      document.querySelectorAll('.composer-attachment-name'),
      (element) => element.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    succeeded: 2,
    draft: 'Held text',
    attachments: ['example-notes.txt'],
  })
})

it.each([
  {
    name: '⌘↵ holds the message until the session is idle',
    send: () => userEvent.keyboard('{Meta>}{Enter}{/Meta}'),
    body: { content: 'A message', whenIdle: true },
  },
  {
    name: 'the button holds the message until the session is idle',
    send: () => userEvent.click(find('.composer-when-idle-button')),
    body: { content: 'A message', whenIdle: true },
  },
  {
    name: '↵ sends the message at once',
    send: () => userEvent.keyboard('{Enter}'),
    body: { content: 'A message' },
  },
])('$name while the session works', async ({ send, body }) => {
  const posted: unknown[] = []
  await renderPane(
    () => [],
    (_url, requestBody) => {
      posted.push(requestBody)
      return jsonResponse({ ok: true, queuedPromptId: 'sent-prompt' })
    },
  )

  await act(async () => userEvent.fill(replyField(), 'A message'))
  await act(async () => send())
  await waitFor(() => posted.length === 1)

  expect(posted).toEqual([
    { ...body, messageId: expect.any(String) as unknown },
  ])
})

it('offers only an immediate send once the turn has ended', async () => {
  const posted: unknown[] = []
  await renderPane(
    () => [],
    (_url, requestBody) => {
      posted.push(requestBody)
      return jsonResponse({ ok: true, queuedPromptId: 'sent-prompt' })
    },
    {
      ...session,
      activityStatus: 'stopped',
      runningTaskCounts: { backgroundTasks: 1, subagents: 0 },
    },
  )

  await act(async () => userEvent.fill(replyField(), 'A message'))
  const button = document.querySelector('.composer-when-idle-button')
  await act(async () => userEvent.keyboard('{Meta>}{Enter}{/Meta}'))
  await waitFor(() => posted.length === 1)

  const snapshot = () => ({ button, posted })
  expect(snapshot()).toEqual({
    button: null,
    posted: [
      { content: 'A message', messageId: expect.any(String) as unknown },
    ],
  })
})

it('puts a cancelled message back before the draft', async () => {
  let cancelled = false
  const urls: string[] = []
  await renderPane(
    () => (cancelled ? [] : [heldMessage]),
    (url) => {
      urls.push(url)
      cancelled = true
      return jsonResponse({
        ok: true,
        content: 'Held text',
        attachments: [
          {
            name: 'example-notes.txt',
            mimeType: 'text/plain',
            size: 4,
            data: window.btoa('note'),
          },
        ],
      })
    },
  )
  await waitFor(
    () => document.querySelector('.chat-held-actions button') !== null,
  )
  await act(async () => userEvent.fill(replyField(), 'Draft text'))

  await act(async () => userEvent.click(find('.chat-held-cancel')))
  await waitFor(() => document.querySelector('.chat-held-actions') === null)

  const textarea = replyField()
  const snapshot = () => ({
    urls,
    draft: textarea.value,
    focused: document.activeElement === textarea,
    cursor: textarea.selectionStart,
    attachments: Array.from(
      document.querySelectorAll('.composer-attachment-name'),
      (element) => element.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    urls: ['/api/sessions/held-session/queued-prompts/held-prompt/cancel'],
    draft: 'Held text\n\nDraft text',
    focused: true,
    cursor: 'Held text\n\nDraft text'.length,
    attachments: ['example-notes.txt'],
  })
})

it('keeps a failing send after messages are cancelled during it', async () => {
  let held = ['first', 'second']
  let resolveSend: (response: Response) => void = () => undefined
  const send = new Promise<Response>((resolve) => {
    resolveSend = resolve
  })
  await renderPane(
    () =>
      held.map((id) => ({
        ...heldMessage,
        content: [{ type: 'text', text: id }],
        queuedPromptId: id,
      })),
    (url) => {
      const id = held.find((id) => url.endsWith(`/${id}/cancel`))
      if (id === undefined) return send
      held = held.filter((other) => other !== id)
      return jsonResponse({ ok: true, content: id, attachments: [] })
    },
  )
  // The message being sent has a disabled Cancel of its own.
  const cancelButtons = () =>
    document.querySelectorAll('.chat-held-cancel:enabled')
  await waitFor(() => cancelButtons().length === 2)
  await act(async () => userEvent.fill(replyField(), 'A message'))
  await act(async () => userEvent.keyboard('{Enter}'))

  await act(async () => userEvent.click(find('.chat-held-cancel:enabled')))
  await waitFor(() => replyField().value === 'first')
  await waitFor(() => cancelButtons().length === 1)
  await act(async () => userEvent.click(find('.chat-held-cancel:enabled')))
  await waitFor(() => replyField().value === 'second\n\nfirst')
  await act(async () => {
    resolveSend(jsonResponse({ error: 'send failed' }, 500))
    await send
  })
  await waitFor(() => replyField().value !== 'second\n\nfirst')

  expect(replyField().value).toBe('second\n\nfirst\n\nA message')
})

it('offers no retry for a message that is no longer held', async () => {
  const urls: string[] = []
  await renderPane(
    () => [heldMessage],
    (url) => {
      urls.push(url)
      return jsonResponse({ error: 'queued prompt is not held' }, 409)
    },
  )
  await waitFor(
    () => document.querySelector('.chat-held-actions button') !== null,
  )

  await act(async () => userEvent.click(find('.chat-held-actions button')))
  await waitFor(() => document.querySelector('.async-action-error') !== null)

  const toast = find('.async-action-item--toast')
  const snapshot = () => ({
    urls,
    title: toast.querySelector('strong')?.textContent,
    error: toast.querySelector('.async-action-error')?.textContent,
    buttons: Array.from(
      toast.querySelectorAll('button'),
      (button) => button.ariaLabel ?? button.textContent,
    ),
  })
  expect(snapshot()).toEqual({
    urls: ['/api/sessions/held-session/queued-prompts/held-prompt/send-now'],
    title: 'Could not send message',
    error: 'The message is no longer waiting.',
    buttons: ['Dismiss'],
  })
})

const queuedMessage = (id: string): ChatItem => ({
  type: 'queued_user',
  content: [{ type: 'text', text: id }],
  queuedPromptId: id,
})

const rowButtons = () =>
  Array.from(document.querySelectorAll('.chat-user-group'), (row) =>
    Array.from(
      row.querySelectorAll<HTMLButtonElement>('.chat-held-actions button'),
      (button) =>
        `${button.textContent}${button.disabled ? ' (disabled)' : ''}`,
    ),
  )

it.each([
  {
    name: 'one queued message on Claude Code',
    engine: 'claude' as const,
    ids: ['first'],
    buttons: [['Send now', 'Cancel']],
  },
  {
    name: 'two queued messages on Claude Code',
    engine: 'claude' as const,
    ids: ['first', 'second'],
    buttons: [['Cancel'], ['Send all 2 now', 'Cancel']],
  },
  {
    name: 'two queued messages on Codex',
    engine: 'codex' as const,
    ids: ['first', 'second'],
    buttons: [[], ['Send all 2 now']],
  },
  {
    name: 'queued messages followed by one waiting for idle',
    engine: 'claude' as const,
    ids: ['first', 'second'],
    waiting: [heldMessage],
    buttons: [['Cancel'], ['Send all 2 now', 'Cancel'], ['Send now', 'Cancel']],
  },
])('offers the buttons of $name', async ({ engine, ids, waiting, buttons }) => {
  await renderPane(
    // Input typed in the terminal has no ID and is not counted.
    () => [
      { type: 'queued_user', content: [{ type: 'text', text: 'typed' }] },
      ...ids.map(queuedMessage),
      ...(waiting ?? []),
    ],
    cancelledResponse,
    { ...session, engine },
  )
  await waitFor(() => document.querySelector('.chat-held-actions') !== null)

  expect(rowButtons()).toEqual([[], ...buttons])
})

it('sends all queued messages and disables their buttons meanwhile', async () => {
  const urls: string[] = []
  let resolveSend: (response: Response) => void = () => undefined
  const send = new Promise<Response>((resolve) => {
    resolveSend = resolve
  })
  await renderPane(
    () => ['first', 'second'].map(queuedMessage),
    (url) => {
      urls.push(url)
      return send
    },
  )
  await waitFor(() => document.querySelector('.chat-held-actions') !== null)

  await act(async () =>
    userEvent.click(find('.chat-held-actions button:not(.chat-held-cancel)')),
  )

  const snapshot = () => ({ urls, buttons: rowButtons() })
  expect(snapshot()).toEqual({
    urls: ['/api/sessions/held-session/queued-prompts/second/send-now'],
    buttons: [
      ['Cancel (disabled)'],
      ['Send all 2 now (disabled)', 'Cancel (disabled)'],
    ],
  })
  // A send left pending would hold back the updates of the following tests.
  await act(async () => {
    resolveSend(jsonResponse({ ok: true }))
    await send
  })
})

it('does not bring back a message cancelled before its send has finished', async () => {
  let listed: ChatItem[] = []
  let sentId = ''
  let resolveSend: (response: Response) => void = () => undefined
  const send = new Promise<Response>((resolve) => {
    resolveSend = resolve
  })
  const reopen = await renderPane(
    () => listed,
    (url, body) => {
      if (url.endsWith('/messages')) {
        if (typeof body === 'object' && body !== null && 'messageId' in body) {
          sentId = String(body.messageId)
        }
        return send
      }
      listed = []
      return jsonResponse({ ok: true, content: 'A message', attachments: [] })
    },
  )
  await act(async () => userEvent.fill(replyField(), 'A message'))
  await act(async () => userEvent.keyboard('{Enter}'))
  await waitFor(() => sentId !== '')
  listed = [queuedMessage(sentId)]
  reopen()
  await waitFor(
    () => document.querySelector('.chat-held-cancel:enabled') !== null,
  )

  await act(async () => userEvent.click(find('.chat-held-cancel')))
  await waitFor(
    () => document.querySelector('.async-action-item--success') !== null,
  )

  const snapshot = () => ({
    rows: rowButtons(),
    draft: replyField().value,
  })
  expect(snapshot()).toEqual({ rows: [], draft: 'A message' })
  await act(async () => {
    resolveSend(jsonResponse({ ok: true, queuedPromptId: sentId }))
    await send
  })
})

it('counts a message still being sent and disables its buttons', async () => {
  let resolveSend: (response: Response) => void = () => undefined
  const send = new Promise<Response>((resolve) => {
    resolveSend = resolve
  })
  await renderPane(
    () => [queuedMessage('first')],
    () => send,
  )
  await waitFor(() => document.querySelector('.chat-held-actions') !== null)
  await act(async () => userEvent.fill(replyField(), 'A message'))
  await act(async () => userEvent.keyboard('{Enter}'))
  await waitFor(() => rowButtons().length === 2)

  expect(rowButtons()).toEqual([
    ['Cancel'],
    ['Send all 2 now (disabled)', 'Cancel (disabled)'],
  ])
  await act(async () => {
    resolveSend(jsonResponse({ ok: true, queuedPromptId: 'sent-prompt' }))
    await send
  })
})

it('disables only the row being cancelled, then offers Send now on the one left', async () => {
  let listed = ['first', 'second']
  let resolveCancel: (response: Response) => void = () => undefined
  const cancel = new Promise<Response>((resolve) => {
    resolveCancel = resolve
  })
  await renderPane(
    () => listed.map(queuedMessage),
    () => cancel,
  )
  await waitFor(() => rowButtons().length === 2)

  await act(async () => userEvent.click(find('.chat-held-cancel')))
  const during = rowButtons()
  listed = ['second']
  await act(async () => {
    resolveCancel(jsonResponse({ ok: true, content: 'first', attachments: [] }))
    await cancel
  })
  await waitFor(() => rowButtons().length === 1)

  const snapshot = () => ({ during, after: rowButtons() })
  expect(snapshot()).toEqual({
    during: [['Cancel (disabled)'], ['Send all 2 now', 'Cancel']],
    after: [['Send now', 'Cancel']],
  })
})

it.each([
  {
    name: 'counts the queued messages of every loaded range',
    latestId: 'second',
    buttons: [['Cancel'], ['Send all 2 now', 'Cancel']],
  },
  {
    name: 'counts a queued message shown in two ranges once',
    latestId: 'first',
    buttons: [
      ['Send now', 'Cancel'],
      ['Send now', 'Cancel'],
    ],
  },
])('$name', async ({ latestId, buttons }) => {
  await renderPane(
    () => [queuedMessage(latestId)],
    cancelledResponse,
    session,
    [
      { type: 'assistant', id: 'linked', text: 'Linked' },
      queuedMessage('first'),
    ],
  )
  await waitFor(() => rowButtons().length === 2)

  expect(rowButtons()).toEqual(buttons)
})
