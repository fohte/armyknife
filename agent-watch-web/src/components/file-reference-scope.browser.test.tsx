import '#index.css'

import type { ComponentProps } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { page, userEvent } from 'vitest/browser'

import { ConversationMessageRow } from '#components/conversation-message-row'
import { retrySource } from '#components/file-story-fixtures.test'
import { MarkdownSessionLinksProvider } from '#components/markdown-session-links'
import { PendingCards } from '#components/pending-cards'
import { ReferencedFilesProvider } from '#referenced-files-provider'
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

function shownInPendingList() {
  return {
    listOrSheets: [
      ...document.querySelectorAll('.pending-cards-list, [role="dialog"]'),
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
    onCardEditingChange: () => undefined,
  }
}

const fileLink = () =>
  page.getByRole('link', { name: 'src/notify/retry.ts:12' })
const openWholeFile = () =>
  page.getByRole('button', { name: 'Open the whole file' })

it('links a file that was found and opens it under the message and over it', async () => {
  root.render(
    <ReferencedFilesProvider>
      <ConversationMessageRow
        actions={null}
        actionsReady={false}
        isMobile={false}
        message={{
          type: 'assistant',
          text: 'Compare `src/notify/retry.ts:12` with `origin/master`. See [`src/notify/retry.ts`](https://example.com/guide).',
        }}
        pendingAction={null}
        openInTerminalStatus={null}
        onAction={() => Promise.resolve(false)}
        onOpenInTerminal={() => undefined}
        onSelectSession={() => undefined}
        sessionEngine="claude"
        sessionId="session-a"
      />
    </ReferencedFilesProvider>,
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

it("opens a file of another session's waiting card and keeps the list on Esc", async () => {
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
    listOrSheets: ['1 waiting for you'],
    excerptBelowCard: true,
    wholeFile: false,
  }

  await userEvent.click(fileLink())
  await expect.poll(shownInPendingList).toEqual(opened)

  await userEvent.click(openWholeFile())
  await expect.poll(shownInPendingList).toEqual({ ...opened, wholeFile: true })

  await userEvent.keyboard('{Escape}')
  await expect.poll(shownInPendingList).toEqual(opened)
  expect(lookups).toEqual([
    JSON.stringify({
      files: [{ session_id: 'session-b', path: 'src/notify/retry.ts' }],
    }),
  ])
})

it('opens a file from the phone sheet of waiting cards without closing it', async () => {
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
    listOrSheets: ['1 waiting for you'],
    excerptBelowCard: true,
    wholeFile: false,
  }

  await userEvent.click(fileLink())
  await userEvent.click(page.getByRole('link', { name: 'Read the file' }))
  await expect.poll(shownInPendingList).toEqual(opened)

  await userEvent.click(openWholeFile())
  await expect.poll(shownInPendingList).toEqual({ ...opened, wholeFile: true })

  await userEvent.click(page.getByTitle('Close (Esc)'))
  await expect.poll(shownInPendingList).toEqual(opened)
})
