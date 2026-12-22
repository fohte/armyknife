import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import {
  MarkdownMessage,
  MarkdownSessionLinksProvider,
} from '#components/markdown-message'
import {
  createReferencedItemStores,
  type ReferencedGithubItem,
  ReferencedItemsContext,
  type ReferencedTask,
} from '#referenced-items'

const task: ReferencedTask = {
  number: 2048,
  title: 'Pass the retry limit through the config',
  state: 'todo',
  priority: 2,
  labels: ['notify', 'config'],
}

const pullRequest: ReferencedGithubItem = {
  reference: 'sample-org/example-service#2061',
  title: 'Move notification retries into retry()',
  kind: 'pull_request',
  state: 'open',
}

const taskUrl = 'https://tq.fohte.net/tasks/2048'
const pullRequestUrl =
  'https://github.com/sample-org/example-service/issues/2061'

let container: HTMLDivElement
let root: Root

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
})

afterEach(() => {
  act(() => {
    root.unmount()
  })
  container.remove()
  vi.unstubAllGlobals()
})

// Answers each lookup with the next response prepared for its kind.
function stubReferences(responses: {
  tasks?: Response[]
  github?: Response[]
}) {
  const fetcher = vi.fn<typeof fetch>((_, init) => {
    const body = typeof init?.body === 'string' ? init.body : ''
    const kind = body.startsWith('{"tasks"') ? 'tasks' : 'github'
    const response = responses[kind]?.shift()
    return Promise.resolve(response ?? new Response(null, { status: 500 }))
  })
  vi.stubGlobal('fetch', fetcher)
  return fetcher
}

function answer(body: unknown) {
  return new Response(JSON.stringify(body))
}

// Lets the lookups answer and React render what they say.
async function settle() {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 50))
  })
}

async function renderMessage(markdown: string, { isMobile = false } = {}) {
  const items = createReferencedItemStores()
  act(() => {
    root.render(
      <ReferencedItemsContext.Provider value={items}>
        <MarkdownSessionLinksProvider sessions={[]} isMobile={isMobile}>
          <MarkdownMessage>{markdown}</MarkdownMessage>
        </MarkdownSessionLinksProvider>
      </ReferencedItemsContext.Provider>,
    )
  })
  await settle()
}

function links() {
  return Array.from(container.querySelectorAll('a'), (link) => ({
    href: link.getAttribute('href'),
    text: link.textContent,
    state: link.querySelector('svg')?.getAttribute('aria-label') ?? null,
    target: link.target,
  }))
}

function firstLink() {
  const link = container.querySelector('a')
  if (link === null) throw new Error('Expected a link')
  return link
}

it('gives the first mention in a message its title and keeps code as written', async () => {
  stubReferences({
    tasks: [answer({ tasks: { found: [task], failed: [] } })],
    github: [answer({ github: { found: [pullRequest], failed: [] } })],
  })

  await renderMessage(
    'See tq-2048 and sample-org/example-service#2061, then TQ-2048 and `tq-2048`.',
  )

  const link = (href: string, text: string, state: string | null) => ({
    href,
    text,
    state,
    target: '_blank',
  })
  expect(links()).toEqual([
    link(taskUrl, `tq-2048${task.title}`, 'To do'),
    link(
      pullRequestUrl,
      `sample-org/example-service#2061${pullRequest.title}`,
      'Open',
    ),
    link(taskUrl, 'TQ-2048', 'To do'),
    link(taskUrl, 'tq-2048', null),
  ])
})

it('keeps a missing task as text and a failed lookup as a gray link', async () => {
  const message =
    'tq-9999 does not exist, and sample-org/example-service#2061 cannot be read.'
  stubReferences({
    tasks: [answer({ tasks: { found: [], failed: [] } })],
    github: [
      answer({
        github: { found: [], failed: ['sample-org/example-service#2061'] },
      }),
    ],
  })

  await renderMessage(message)

  const getActual = () => ({ text: container.textContent, links: links() })
  expect(getActual()).toEqual({
    text: message,
    links: [
      {
        href: pullRequestUrl,
        text: 'sample-org/example-service#2061',
        state: 'GitHub',
        target: '_blank',
      },
    ],
  })
})

it('looks up a failed reference again when its card is shown', async () => {
  const fetcher = stubReferences({
    github: [
      new Response(null, { status: 500 }),
      answer({ github: { found: [pullRequest], failed: [] } }),
    ],
  })
  await renderMessage('sample-org/example-service#2061')
  const before = firstLink().textContent

  await act(async () => {
    await userEvent.hover(firstLink())
    await new Promise((resolve) => setTimeout(resolve, 250))
  })
  await settle()

  const getActual = () => ({
    before,
    after: firstLink().textContent,
    requests: fetcher.mock.calls.length,
  })
  expect(getActual()).toEqual({
    before: 'sample-org/example-service#2061',
    after: `sample-org/example-service#2061${pullRequest.title}`,
    requests: 2,
  })
})

it('shows the card in a sheet on a tap, with a button that opens tq', async () => {
  stubReferences({
    tasks: [answer({ tasks: { found: [task], failed: [] } })],
  })
  await renderMessage('tq-2048', { isMobile: true })

  await act(async () => userEvent.click(firstLink()))

  const sheet = document.querySelector('[role="dialog"]')
  const button = sheet?.querySelector<HTMLAnchorElement>(
    '.reference-card-action > a',
  )
  const getActual = () => ({
    sheet: sheet?.getAttribute('aria-label'),
    card: sheet?.querySelector('.reference-card')?.textContent,
    button: {
      href: button?.getAttribute('href'),
      target: button?.target,
    },
  })
  expect(getActual()).toEqual({
    sheet: 'Reference',
    card: `tq-2048${task.title}To doP2notifyconfigOpen in tq ↗`,
    button: { href: taskUrl, target: '_blank' },
  })
})
