import '#index.css'

import { act, type ComponentProps, type ReactNode } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, onTestFinished, vi } from 'vitest'
import { page, userEvent } from 'vitest/browser'

import { MarkdownSessionLinksProvider } from '#components/markdown-session-links'
import { PendingCards } from '#components/pending-cards'
import {
  sampleTodo,
  sessionWaitingForCritReview,
} from '#components/pending-cards-fixtures.test'
import {
  TitleReferences,
  titleWithReferences,
} from '#components/title-reference-fixtures.test'
import { ReferencedFilesProvider } from '#referenced-files-provider'
import {
  createReferencedItemStores,
  ReferencedItemsContext,
} from '#referenced-items'
import type { PendingCard, Session } from '#types'

const session = sessionWaitingForCritReview('sample-parent', {
  ancestorSessionIds: [],
  isWaitingForCritReview: false,
})
const child = sessionWaitingForCritReview('sample-child', {
  ancestorSessionIds: [session.id],
  isWaitingForCritReview: false,
})

function todo(title: string, writer: Session = session): PendingCard {
  const card = sampleTodo(writer, 1)
  return { ...card, item: { ...card.item, title } }
}

let container: HTMLDivElement
let root: Root

beforeEach(async () => {
  const { innerWidth, innerHeight } = window
  onTestFinished(() => page.viewport(innerWidth, innerHeight))
  await page.viewport(1000, 844)
  container = document.createElement('div')
  container.style.paddingTop = 'calc(100dvh - 80px)'
  document.body.append(container)
  root = createRoot(container)
})

afterEach(() => {
  act(() => {
    root.unmount()
  })
  container.remove()
  window.localStorage.clear()
  vi.unstubAllGlobals()
})

function pendingCards(
  card: PendingCard,
  overrides: Partial<ComponentProps<typeof PendingCards>> = {},
) {
  return (
    <PendingCards
      session={session}
      sessions={[]}
      cards={[card]}
      isMobile={false}
      actions={null}
      actionsReady
      onOpenChange={() => undefined}
      onAction={() => Promise.resolve(true)}
      onSelectSession={() => undefined}
      onCardEditingChange={() => undefined}
      {...overrides}
    />
  )
}

function render(children: ReactNode) {
  act(() => {
    root.render(children)
  })
}

const rowTitle = '.pending-cards-list .pending-card-row-heading > strong'
const lineTitle = '.pending-cards-detail'
const rowButton = '.pending-cards-list .pending-card-row-trigger'

function find(selector: string) {
  const element = document.querySelector(selector)
  if (element === null) throw new Error(`Missing element: ${selector}`)
  return element
}

async function press(
  element: Element,
  options?: Parameters<typeof userEvent.click>[1],
) {
  await act(async () => {
    await userEvent.click(element, options)
  })
}

// Presses the row where the target is drawn, as the content of a row lets a
// press through to the button under it.
async function pressRowAt(target: Element) {
  const button = find(rowButton)
  const outer = button.getBoundingClientRect()
  const [inner] = target.getClientRects()
  if (inner === undefined) throw new Error('The target is not drawn')
  await press(button, {
    position: {
      x: inner.left - outer.left + 2,
      y: inner.top - outer.top + inner.height / 2,
    },
  })
}

function shownTitle(selector: string) {
  const title = find(selector)
  const all = (query: string) => [...title.querySelectorAll(query)]
  return {
    text: title.textContent,
    code: all('code').map((element) => element.textContent),
    icons: all('svg').map((element) => element.getAttribute('aria-label')),
    links: all('a').map((element) => element.getAttribute('href')),
    underlines: all('.reference-link').map(
      (element) => getComputedStyle(element).textDecorationLine,
    ),
  }
}

const unpressable = {
  text: 'retry() limit: sample-org/example-service#2061Move notification retries into retry() or tq-2048Pass the retry limit through the config, see the guide',
  code: ['retry()'],
  icons: ['Open', 'To do'],
  links: [],
  underlines: ['none', 'none'],
}
const pressable = {
  ...unpressable,
  links: [
    'https://github.com/sample-org/example-service/issues/2061',
    'https://tq.fohte.net/tasks/2048',
    'https://example.test/guide',
  ],
  underlines: ['underline', 'underline'],
}

it('links the references of a title only in the opened row', async () => {
  render(
    <TitleReferences>
      {pendingCards(todo(titleWithReferences))}
    </TitleReferences>,
  )
  const closed = shownTitle(rowTitle)
  await pressRowAt(find(`${rowTitle} .reference-link`))
  const opened = shownTitle(rowTitle)
  await press(find('.pending-cards-line'))
  const line = shownTitle(lineTitle)
  await press(find(`${lineTitle} .reference-link`))
  const shown = () => ({
    closed,
    opened,
    line,
    listedByPressOnLine: document.querySelector(rowTitle) !== null,
    linksInButtons: document.querySelectorAll('button a').length,
  })

  expect(shown()).toEqual({
    closed: unpressable,
    opened: pressable,
    line: unpressable,
    listedByPressOnLine: true,
    linksInButtons: 0,
  })
})

it('keeps the row open on a press of a link and closes it elsewhere', async () => {
  // Keeps the browser from following the links.
  const stay = (event: Event) => {
    const { target } = event
    if (target instanceof Element && target.closest('a') !== null) {
      event.preventDefault()
    }
  }
  window.addEventListener('click', stay, true)
  onTestFinished(() => {
    window.removeEventListener('click', stay, true)
  })
  render(
    <TitleReferences>
      {pendingCards(todo('Check tq-2048'), { defaultOpen: true })}
    </TitleReferences>,
  )
  const state = () => ({
    name: find(rowButton).getAttribute('aria-label'),
    expanded: find(rowButton).getAttribute('aria-expanded'),
  })

  await press(find(`${rowTitle} a`))
  const afterLink = state()
  await pressRowAt(find('.pending-cards-list .pending-card-row-kind'))
  const afterRow = state()
  const states = () => ({ afterLink, afterRow })

  expect(states()).toEqual({
    afterLink: { name: 'To-do Check tq-2048', expanded: 'true' },
    afterRow: { name: 'To-do Check tq-2048', expanded: 'false' },
  })
})

it('shows the sheet of a reference on a phone', async () => {
  render(
    <TitleReferences>
      <MarkdownSessionLinksProvider sessions={[]} isMobile>
        {pendingCards(todo('Check tq-2048'), {
          isMobile: true,
          defaultOpen: true,
        })}
      </MarkdownSessionLinksProvider>
    </TitleReferences>,
  )
  await press(find(`${rowTitle} a`))
  const shown = () => ({
    sheets: Array.from(document.querySelectorAll('[role="dialog"]'), (sheet) =>
      sheet.getAttribute('aria-label'),
    ),
    expanded: find(rowButton).getAttribute('aria-expanded'),
  })

  expect(shown()).toEqual({ sheets: ['Reference'], expanded: 'true' })
})

const childProposal = {
  status: 'found' as const,
  value: {
    reference: `${child.id}/proposal-3`,
    title: 'Choose the retry limit',
    state: 'waiting' as const,
  },
}
const cardKeys = new Set([childProposal.value.reference])

function items() {
  const stores = createReferencedItemStores()
  return {
    ...stores,
    cards: {
      ...stores.cards,
      get: () => childProposal,
      linkableKeys: () => cardKeys,
      request: () => undefined,
      retry: () => undefined,
    },
  }
}

const childItems = items()

function shownExcerpt() {
  const excerpt = document.querySelector(
    '.pending-cards-list .pending-card-row-excerpt',
  )
  return excerpt === null
    ? null
    : {
        after: excerpt.previousElementSibling?.className,
        file: excerpt.querySelector('.file-view') !== null,
        padding: getComputedStyle(excerpt).paddingInline,
      }
}

it('resolves a shorthand on the folded line as the session that wrote the card', async () => {
  render(
    <ReferencedItemsContext.Provider value={childItems}>
      <MarkdownSessionLinksProvider sessions={[]}>
        {pendingCards(todo('proposal-3', child), { defaultFolded: true })}
      </MarkdownSessionLinksProvider>
    </ReferencedItemsContext.Provider>,
  )

  await expect
    .poll(() => shownTitle(lineTitle))
    .toEqual({
      text: 'proposal-3Choose the retry limit',
      code: [],
      icons: ['Waiting for you'],
      links: [],
      underlines: ['none'],
    })
})

it('resolves what a title names as the session that wrote the card', async () => {
  vi.stubGlobal('fetch', (url: string) =>
    Promise.resolve(
      Response.json(
        url === '/api/references'
          ? {
              sessions: [],
              files: [{ session_id: child.id, path: 'src/notify/retry.ts' }],
            }
          : { content: 'export const limit = 3\n' },
      ),
    ),
  )
  render(
    <ReferencedItemsContext.Provider value={childItems}>
      <ReferencedFilesProvider>
        <MarkdownSessionLinksProvider sessions={[]}>
          {pendingCards(todo('proposal-3 and `src/notify/retry.ts:1`', child), {
            defaultOpen: true,
          })}
        </MarkdownSessionLinksProvider>
      </ReferencedFilesProvider>
    </ReferencedItemsContext.Provider>,
  )
  const links = () =>
    Array.from(document.querySelectorAll(`${rowTitle} a`), (link) =>
      link.getAttribute('href'),
    )
  await expect
    .poll(links)
    .toEqual([`?session=${child.id}&message=proposal-3`, '#'])

  await press(find(`${rowTitle} a[href="#"]`))
  await expect
    .poll(shownExcerpt)
    .toEqual({ after: 'pending-card-body', file: true, padding: '16px' })

  // Closing the row and opening it again leaves no excerpt.
  await pressRowAt(find('.pending-cards-list .pending-card-row-kind'))
  const closed = shownExcerpt()
  await pressRowAt(find('.pending-cards-list .pending-card-row-kind'))
  const excerpts = () => ({ closed, reopened: shownExcerpt() })

  expect(excerpts()).toEqual({ closed: null, reopened: null })
})
