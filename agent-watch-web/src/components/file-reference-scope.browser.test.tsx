import '#index.css'

import type { ComponentProps } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { page, userEvent } from 'vitest/browser'

import { ConversationMessageRow } from '#components/conversation-message-row'
import { FileReferenceScope } from '#components/file-reference-scope'
import { retrySource } from '#components/file-story-fixtures.test'
import { MarkdownMessage } from '#components/markdown-message'
import { ReferencesAsWritten } from '#components/markdown-reference-links'
import { MarkdownSessionLinksProvider } from '#components/markdown-session-links'
import { PendingCards } from '#components/pending-cards'
import { ReferencedFilesProvider } from '#referenced-files-provider'
import {
  createReferencedItemStores,
  ReferencedItemsContext,
} from '#referenced-items'
import type { PendingCard, Session } from '#types'

let container: HTMLDivElement
let root: Root
let lookups: unknown[]

beforeEach(() => {
  lookups = []
  vi.stubGlobal('fetch', (url: string, init?: RequestInit) => {
    if (url !== '/api/references') {
      return Promise.resolve(Response.json({ content: retrySource }))
    }
    lookups.push(init?.body)
    return Promise.resolve(
      Response.json({
        sessions: [],
        files: ['session-a', 'session-b'].map((session_id) => ({
          session_id,
          path: 'src/notify/retry.ts',
        })),
      }),
    )
  })
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
})

afterEach(() => {
  root.unmount()
  container.remove()
  vi.unstubAllGlobals()
})

const texts = (selector: string) =>
  [...container.querySelectorAll(selector)].map(
    (element) => element.textContent,
  )

function shownInConversation() {
  return {
    links: texts('.reference-link'),
    codes: texts('.markdown-message code'),
    excerptLines: texts('.file-view[data-form="inline"] .file-view-number'),
    wholeFile: document.querySelector('.file-overlay') !== null,
  }
}

function shownCard() {
  return {
    reference: document.querySelector('.reference-card-reference')?.textContent,
    lines: [...document.querySelectorAll('.file-card-code > div')].map(
      (line) => [
        ...[...line.children].map((part) => part.textContent),
        line.getAttribute('data-referenced'),
      ],
    ),
  }
}

function shownInPendingCard() {
  return {
    panelOrSheets: [
      ...document.querySelectorAll('.pending-cards-panel, [role="dialog"]'),
    ].map((element) => element.getAttribute('aria-label')),
    excerptBelowCard:
      document.querySelector('.chat-proposal-card + div .file-view') !== null,
    wholeFile: document.querySelector('.file-overlay') !== null,
  }
}

const session: Session = {
  id: 'session-a',
  category: 'needs_action',
  kind: null,
  isPaused: false,
  title: 'Retry the notifications',
  preview: null,
  elapsedSeconds: 0,
  unread: false,
  task: null,
  repo: 'example/sample',
  project: 'sample flow',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}

const proposal: Extract<PendingCard['item'], { type: 'proposal' }> = {
  type: 'proposal',
  seq: 1,
  title: 'Choose a retry limit',
  summary: 'The limit is read in `src/notify/retry.ts:12`.',
  options: [
    {
      label: 'Three attempts',
      description: null,
      pros: [],
      cons: [],
      recommended: true,
    },
  ],
  answer: null,
  resolved: false,
  resolution: null,
  createdAt: '2026-01-01T00:00:00Z',
  comment: null,
}

function pendingCards(
  card: PendingCard,
  isMobile: boolean,
): ComponentProps<typeof PendingCards> {
  return {
    session,
    sessions: [],
    cards: [card],
    isMobile,
    defaultOpen: true,
    actions: null,
    actionsReady: true,
    onOpenChange: () => undefined,
    onAction: () => Promise.resolve(true),
    onSelectSession: () => undefined,
  }
}

function messageRow(
  message: ComponentProps<typeof ConversationMessageRow>['message'],
) {
  return (
    <ReferencedFilesProvider>
      <ConversationMessageRow
        actions={null}
        actionsReady={false}
        isMobile={false}
        message={message}
        pendingAction={null}
        openInTerminalStatus={null}
        onAction={() => Promise.resolve(false)}
        onOpenInTerminal={() => undefined}
        onSelectSession={() => undefined}
        sessionEngine="claude"
        sessionId="session-a"
      />
    </ReferencedFilesProvider>
  )
}

// The name of the link starts with the label of its icon.
const fileLink = () =>
  page.getByRole('link', { name: 'src/notify/retry.ts:12', exact: false })
const openWholeFile = () =>
  page.getByRole('button', { name: 'Open the whole file' })

it('links a file that was found and opens it under the message and over it', async () => {
  root.render(
    messageRow({
      type: 'assistant',
      text: 'Compare `src/notify/retry.ts:12` with `origin/master`. See [`src/notify/retry.ts`](https://example.com/guide).',
    }),
  )
  // The path inside the Markdown link stays code.
  const closed = {
    links: ['src/notify/retry.ts:12'],
    codes: ['origin/master', 'src/notify/retry.ts'],
    excerptLines: [],
    wholeFile: false,
  }
  const opened = {
    ...closed,
    excerptLines: ['9', '10', '11', '12', '13', '14', '15'],
  }
  await expect.poll(shownInConversation).toEqual(closed)

  await userEvent.click(fileLink())
  await expect.poll(shownInConversation).toEqual(opened)

  await userEvent.click(openWholeFile())
  await expect.poll(shownInConversation).toEqual({ ...opened, wholeFile: true })

  await userEvent.keyboard('{Escape}')
  await expect.poll(shownInConversation).toEqual(opened)

  await userEvent.click(fileLink())
  await expect.poll(shownInConversation).toEqual(closed)
})

it('shows the referenced line and the lines around it in a card on hover', async () => {
  root.render(
    messageRow({
      type: 'assistant',
      text: 'See `src/notify/retry.ts:12`.',
    }),
  )

  await userEvent.hover(fileLink())

  await expect.poll(shownCard).toEqual({
    reference: 'src/notify/retry.ts:12',
    lines: [
      ['10', 'export async function retry(send: Send, limit: number) {', null],
      ['11', '  for (let i = 1; ; i++) {', null],
      ['12', '    try { return await send() }', 'true'],
      ['13', '    catch (e) { if (i >= limit) throw e }', null],
      ['14', '    await sleep(FIRST_WAIT_MS * 2 ** (i - 1))', null],
    ],
  })
})

it('shows every way of writing a file as the same file link', async () => {
  const relative = 'src/notify/retry.ts'
  const absolute = `/repo/${relative}`
  const files = [
    { session_id: 'session-a', path: relative },
    { session_id: 'session-a', path: absolute, relative_path: relative },
    // react-markdown empties the first as a link, and encodes the second.
    { session_id: 'session-a', path: 'Cargo.toml' },
    { session_id: 'session-a', path: 'docs/my notes.md' },
  ]
  vi.stubGlobal('fetch', (url: string) =>
    Promise.resolve(
      Response.json(
        url === '/api/references'
          ? { sessions: [], files }
          : { content: retrySource },
      ),
    ),
  )
  root.render(
    messageRow({
      type: 'assistant',
      text: [
        `\`${absolute}:12\``,
        `[**retry.ts**](${absolute}#L12)`,
        `[\`notify/retry.ts:12\`](${relative})`,
        `[the retry loop](${relative}#L12-L14)`,
        '[manifest](Cargo.toml:12)',
        '[notes](<docs/my notes.md>)',
        '[gone](src/gone.ts)',
        `[![diagram](/fixture-illustration.png)](${relative})`,
      ].join(' / '),
    }),
  )
  const shown = () => ({
    text: texts('.markdown-message'),
    others: texts('.markdown-message a:not(.reference-link)'),
    expanded: [...container.querySelectorAll('a.reference-link')].map((link) =>
      link.getAttribute('aria-expanded'),
    ),
  })
  const same = `${relative}:12`
  const closed = {
    text: [
      [
        same,
        same,
        same,
        `the retry loop ${relative}:12-14`,
        'manifest Cargo.toml:12',
        'notes docs/my notes.md',
        'gone',
        'Open link',
      ].join(' / '),
    ],
    others: ['gone', 'Open link'],
    expanded: ['false', 'false', 'false', 'false', 'false', 'false'],
  }
  await expect.poll(shown).toEqual(closed)

  container.querySelector<HTMLElement>('a.reference-link')?.click()

  await expect.poll(shown).toEqual({
    ...closed,
    expanded: ['true', 'true', 'true', 'false', 'false', 'false'],
  })
})

it('keeps a link in a document as written', async () => {
  root.render(
    <>
      <ReferencesAsWritten value>
        {messageRow({
          type: 'assistant',
          text: '[the source](src/notify/retry.ts)',
        })}
      </ReferencesAsWritten>
      {messageRow({
        type: 'assistant',
        text: 'See `src/notify/retry.ts:12`.',
      })}
    </>,
  )

  await expect
    .poll(() => ({
      text: texts('.markdown-message'),
      links: texts('.reference-link'),
    }))
    .toEqual({
      text: ['the source', 'See src/notify/retry.ts:12.'],
      links: ['src/notify/retry.ts:12'],
    })
})

it.each([
  {
    name: 'a pressable title',
    props: { asTitle: 'link' },
    pressable: 'a',
  },
  { name: 'a still title', props: { asTitle: 'still' }, pressable: 'span' },
  { name: 'an inline text', props: { inline: true }, pressable: 'a' },
] as const)(
  'shows a link to a file as a file link in $name',
  async ({ props, pressable }) => {
    root.render(
      <ReferencedFilesProvider>
        <FileReferenceScope sessionId="session-a">
          <MarkdownMessage {...props}>
            [the retry loop](src/notify/retry.ts#L12)
          </MarkdownMessage>
        </FileReferenceScope>
      </ReferencedFilesProvider>,
    )

    await expect
      .poll(() => ({
        text: texts('.markdown-message'),
        links: texts(`${pressable}.reference-link`),
      }))
      .toEqual({
        text: ['the retry loop src/notify/retry.ts:12'],
        links: ['src/notify/retry.ts:12'],
      })
  },
)

it('keeps the height of the excerpt while loading and after a failure, and loads again when reopened', async () => {
  // How the server answers for the content; while null, requests are held back.
  let answer: (() => Response) | null = null
  const held: ((response: Response) => void)[] = []
  const respond = (next: () => Response) => {
    answer = next
    for (const resolve of held.splice(0)) resolve(next())
  }
  vi.stubGlobal('fetch', (url: string) => {
    if (url === '/api/references') {
      const files = [{ session_id: 'session-a', path: 'src/notify/retry.ts' }]
      return Promise.resolve(Response.json({ sessions: [], files }))
    }
    return answer === null
      ? new Promise<Response>((resolve) => {
          held.push(resolve)
        })
      : Promise.resolve(answer())
  })
  root.render(
    messageRow({ type: 'assistant', text: 'See `src/notify/retry.ts:12-14`.' }),
  )
  // A click on the element moves no pointer to it, so no hover card, which
  // would load the file too, is brought up.
  const click = (selector: string) => {
    container.querySelector<HTMLElement>(selector)?.click()
  }
  const excerpt = () => {
    const view = container.querySelector('.file-view')
    const status = view?.querySelector('[role="status"]')
    return {
      status: status?.getAttribute('aria-label') ?? status?.textContent,
      lines: view?.querySelectorAll('.file-view-number').length,
      height: view?.getBoundingClientRect().height,
    }
  }
  const failure = 'Could not load the fileClose it and open it again to retry.'

  await expect.poll(() => texts('.reference-link').length).toBe(1)
  click('.reference-link')
  await expect.poll(() => excerpt().status).toBe('Loading')
  const loading = excerpt()

  respond(() => new Response(null, { status: 500 }))
  await expect.poll(() => excerpt().status).toBe(failure)
  const failed = excerpt()

  click('.file-view-close')
  await expect.poll(() => excerpt().height).toBeUndefined()
  answer = () => Response.json({ content: retrySource })
  click('.reference-link')
  await expect.poll(() => excerpt().lines).toBe(9)
  const found = excerpt()

  const height = found.height
  expect(loading).toEqual({ status: 'Loading', lines: 0, height })
  expect(failed).toEqual({ status: failure, lines: 0, height })
  expect(found).toEqual({ status: undefined, lines: 9, height })
})

it('drops the excerpt of a peer message when it is folded', async () => {
  root.render(
    messageRow({
      type: 'peer',
      direction: 'from',
      session_id: 'session-b',
      content: [{ type: 'text', text: 'See `src/notify/retry.ts:12`.' }],
    }),
  )
  const toggle = () => {
    container.querySelector<HTMLButtonElement>('.chat-peer-toggle')?.click()
  }
  const excerptLines = () => shownInConversation().excerptLines.length

  await expect.poll(() => texts('.reference-link').length).toBe(1)
  toggle()
  const link = '.chat-peer-content a.reference-link'
  await expect.poll(() => texts(link).length).toBe(1)
  container.querySelector<HTMLElement>(link)?.click()
  await expect.poll(excerptLines).toBeGreaterThan(0)

  toggle()

  await expect.poll(excerptLines).toBe(0)
})

it("looks up the paths of a received message in the sender's repository", async () => {
  root.render(
    messageRow({
      type: 'peer',
      direction: 'from',
      session_id: 'session-b',
      session_title: 'Update the sample guide',
      content: [{ type: 'text', text: 'See `src/notify/retry.ts:12`.' }],
    }),
  )

  await expect
    .poll(() => texts('.reference-link'))
    .toEqual(['src/notify/retry.ts:12'])
  expect(lookups).toEqual([
    JSON.stringify({
      files: [{ session_id: 'session-b', path: 'src/notify/retry.ts' }],
    }),
  ])
})

it('links a file, a session, a task and a pull request of one message', async () => {
  const id = '0f9a3c1e-5b7d-4e2a-9c4f-1d6b8a2e7f30'
  const pullRequest = 'sample-org/example-service#2061'
  vi.stubGlobal('fetch', () =>
    Promise.resolve(
      Response.json({
        sessions: [],
        files: [{ session_id: 'session-a', path: 'src/notify/retry.ts' }],
        tasks: {
          found: [
            {
              number: 2048,
              title: 'Pass the retry limit through the config',
              state: 'todo',
              priority: 2,
              labels: [],
            },
          ],
          failed: [],
        },
        github: {
          found: [
            {
              reference: pullRequest,
              title: 'Move notification retries into retry()',
              kind: 'pull_request',
              state: 'open',
            },
          ],
          failed: [],
        },
      }),
    ),
  )
  root.render(
    <ReferencedItemsContext.Provider value={createReferencedItemStores()}>
      <MarkdownSessionLinksProvider
        sessions={[{ id, repo: 'example/sample', task: null }]}
      >
        {messageRow({
          type: 'assistant',
          text: `Read \`src/notify/retry.ts\`, \`${id}\`, \`tq-2048\` and \`${pullRequest}\`.`,
        })}
      </MarkdownSessionLinksProvider>
    </ReferencedItemsContext.Provider>,
  )

  await expect
    .poll(() => texts('.reference-link'))
    .toEqual([
      'src/notify/retry.ts',
      '0f9a3c1e',
      'tq-2048Pass the retry limit through the config',
      `${pullRequest}Move notification retries into retry()`,
    ])
})

it("opens a file of another session's waiting card and keeps the card on Esc", async () => {
  // The card opens upward from the line.
  container.style.paddingTop = 'calc(100dvh - 80px)'
  root.render(
    <ReferencedFilesProvider>
      <PendingCards
        {...pendingCards(
          {
            sessionId: 'session-b',
            sessionTitle: 'Update the sample guide',
            item: proposal,
          },
          false,
        )}
      />
    </ReferencedFilesProvider>,
  )
  const opened = {
    panelOrSheets: ['1 waiting for you'],
    excerptBelowCard: true,
    wholeFile: false,
  }

  await userEvent.click(fileLink())
  await expect.poll(shownInPendingCard).toEqual(opened)

  await userEvent.click(openWholeFile())
  await expect.poll(shownInPendingCard).toEqual({ ...opened, wholeFile: true })

  await userEvent.keyboard('{Escape}')
  await expect.poll(shownInPendingCard).toEqual(opened)
  expect(lookups).toEqual([
    JSON.stringify({
      files: [{ session_id: 'session-b', path: 'src/notify/retry.ts' }],
    }),
  ])
})

it('opens a file from a waiting card on the phone without closing it', async () => {
  // The card opens upward from the line.
  container.style.paddingTop = 'calc(100dvh - 80px)'
  root.render(
    <ReferencedFilesProvider>
      <MarkdownSessionLinksProvider sessions={[]} isMobile>
        <PendingCards
          {...pendingCards(
            {
              sessionId: session.id,
              sessionTitle: session.title,
              own: true,
              item: proposal,
            },
            true,
          )}
        />
      </MarkdownSessionLinksProvider>
    </ReferencedFilesProvider>,
  )
  const opened = {
    panelOrSheets: ['1 waiting for you'],
    excerptBelowCard: true,
    wholeFile: false,
  }

  await userEvent.click(fileLink())
  await userEvent.click(page.getByRole('link', { name: 'Read the file' }))
  await expect.poll(shownInPendingCard).toEqual(opened)

  await userEvent.click(openWholeFile())
  await expect.poll(shownInPendingCard).toEqual({ ...opened, wholeFile: true })

  await userEvent.click(page.getByTitle('Close (Esc)'))
  await expect.poll(shownInPendingCard).toEqual(opened)

  await userEvent.click(openWholeFile())
  await expect.poll(shownInPendingCard).toEqual({ ...opened, wholeFile: true })

  await userEvent.keyboard('{Escape}')
  await expect.poll(shownInPendingCard).toEqual(opened)
})
