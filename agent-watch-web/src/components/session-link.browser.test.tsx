import { act, type ComponentProps, type ReactNode } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { getCommandPaletteShortcut } from '#command-palette-shortcut'
import { MarkdownSessionLinksProvider } from '#components/markdown-session-links'
import { SessionElapsedStartedAtProvider } from '#components/session-elapsed-context'
import { SessionLink } from '#components/session-link'
import { SessionLinkElapsedSecondsContext } from '#components/session-link-elapsed-seconds'
import type { ReferenceEntry } from '#reference-store'
import {
  createReferencedSessionStore,
  ReferencedSessionsContext,
} from '#referenced-sessions'
import type { Session, SessionLinkTarget } from '#types'

const linkedSession: SessionLinkTarget = {
  id: 'aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa',
  kind: 'Plan',
  title: 'Inspect an example workflow',
  preview: 'Review the sample configuration.',
  elapsedSeconds: 120,
  task: { number: 24, priority: 2 },
  repo: 'sample-org/example-service',
}
const openBesideModifier =
  getCommandPaletteShortcut(navigator.platform).modifier === 'metaKey'
    ? '⌘'
    : 'Ctrl'
const clickHint = `Click to open · ${openBesideModifier}-click to open beside`
const expectedCardText = [
  'P2 tq-24',
  'sample-org/example-service',
  // RepositoryLabel renders an invisible copy of the name to measure its width.
  'sample-org/example-service',
  'Inspect an example workflow',
  'Plan',
  'Review the sample configuration. · 2m',
  clickHint,
].join('')

function repositoryLabelText(container: ParentNode | null) {
  return container?.querySelector('.session-repo-label')?.textContent ?? null
}

function cardText() {
  return document.querySelector('.reference-card')?.textContent ?? null
}

let container: HTMLDivElement
let root: Root | null = null

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

function render(children: ReactNode) {
  root ??= createRoot(container)
  act(() => {
    root?.render(children)
  })
}

function renderedLink() {
  const link = container.querySelector('a')
  if (link === null) throw new Error('Expected a session link')
  return link
}

async function hover(element: Element, milliseconds: number) {
  await act(async () => {
    await userEvent.hover(element)
    await new Promise((resolve) => setTimeout(resolve, milliseconds))
  })
}

function ListedSessionLink({
  session,
  ...props
}: Omit<ComponentProps<typeof SessionLink>, 'sessionId'> & {
  session: SessionLinkTarget
}) {
  return (
    <MarkdownSessionLinksProvider sessions={[session]}>
      <SessionLink {...props} sessionId={session.id} />
    </MarkdownSessionLinksProvider>
  )
}

it('updates the linked session elapsed label from the shared clock', async () => {
  vi.useFakeTimers()
  vi.setSystemTime(new Date('2026-11-10T00:00:00.000Z'))
  render(
    <SessionElapsedStartedAtProvider value={Date.now()}>
      <ListedSessionLink open session={linkedSession}>
        sample-session
      </ListedSessionLink>
    </SessionElapsedStartedAtProvider>,
  )
  const before = cardText()

  await act(async () => {
    await vi.advanceTimersByTimeAsync(1_000)
  })

  const getActual = () => ({ before, after: cardText() })
  expect(getActual()).toEqual({
    before: expectedCardText,
    after: expectedCardText.replace('· 2m', '· 2m 1s'),
  })
})

it('shows session details on hover', async () => {
  render(
    <ListedSessionLink session={linkedSession}>
      sample-session
    </ListedSessionLink>,
  )

  const link = renderedLink()
  await hover(link, 250)

  const getActual = () => ({
    linkClass: link.className,
    linkHref: link.getAttribute('href'),
    linkText: link.textContent,
    stateColor: document.querySelector<HTMLElement>(
      '.reference-card-state > strong',
    )?.style.color,
    card: cardText(),
  })
  expect(getActual()).toEqual({
    linkClass: 'reference-link',
    linkHref:
      '?session=aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa&screen=conversation',
    linkText: 'sample-session',
    stateColor: 'var(--aw-color-warning)',
    card: expectedCardText,
  })
})

it('keeps the card open while the pointer is over it', async () => {
  render(
    <ListedSessionLink session={linkedSession}>
      sample-session
    </ListedSessionLink>,
  )
  await hover(renderedLink(), 250)

  const card = document.querySelector('.reference-card')
  if (card === null) throw new Error('Expected the session detail card')
  await hover(card, 50)

  expect(cardText()).toBe(expectedCardText)
})

it.each([
  ['the session title', linkedSession.title, 'Inspect an example workflow'],
  ['the start of the ID for an untitled session', '', 'aaaaaaaa'],
])('titled link shows the state icon and %s', (_, title, text) => {
  render(
    <ListedSessionLink titled session={{ ...linkedSession, title }}>
      sample-session
    </ListedSessionLink>,
  )

  const link = renderedLink()
  const getActual = () => ({
    state: link.querySelector('svg')?.getAttribute('aria-label'),
    text: link.textContent,
  })
  expect(getActual()).toEqual({ state: 'Plan', text })
})

it('hides unavailable session details', () => {
  render(
    <ListedSessionLink
      open
      session={{
        ...linkedSession,
        kind: null,
        preview: null,
        elapsedSeconds: undefined,
        task: null,
        repo: '',
      }}
    >
      sample-session
    </ListedSessionLink>,
  )

  expect(cardText()).toBe(
    ['aaaaaaaa', 'Inspect an example workflow', 'Stopped', clickHint].join(''),
  )
})

// The pointer pauses beside the link, in the gap before the card, where Base UI
// takes it to be heading elsewhere.
it('keeps the card open while the pointer pauses on its way to it', async () => {
  container.style.padding = '300px'
  render(
    <ListedSessionLink session={linkedSession}>
      sample-session
    </ListedSessionLink>,
  )
  const link = renderedLink()
  await hover(link, 250)
  const card = document.querySelector('.reference-card')
  if (card === null) throw new Error('Expected the session detail card')

  const linkRect = link.getBoundingClientRect()
  const containerRect = container.getBoundingClientRect()
  const gapY =
    card.getBoundingClientRect().bottom <= linkRect.top
      ? linkRect.top - 4
      : linkRect.bottom + 4
  await act(async () => {
    await userEvent.hover(container, {
      position: {
        x: linkRect.right + 40 - containerRect.left,
        y: gapY - containerRect.top,
      },
    })
    await new Promise((resolve) => setTimeout(resolve, 100))
  })
  const inGap = cardText()
  await hover(document.querySelector('.reference-card') ?? container, 400)

  const getActual = () => ({ inGap, onCard: cardText() })
  expect(getActual()).toEqual({
    inGap: expectedCardText,
    onCard: expectedCardText,
  })
})

it('shortens a long repository owner while keeping its name visible', async () => {
  render(
    <ListedSessionLink
      open
      session={{
        ...linkedSession,
        repo: 'an-extraordinarily-long-owner-name-for-the-hover-card/repository-name',
      }}
    >
      sample-session
    </ListedSessionLink>,
  )
  await act(async () => {
    await new Promise<void>((resolve) => {
      requestAnimationFrame(() => {
        requestAnimationFrame(() => {
          resolve()
        })
      })
    })
  })

  const repository = document.querySelector<HTMLElement>(
    '.reference-card .session-repo',
  )
  const owner = repository?.querySelector<HTMLElement>('.session-repo-owner')
  const ownerSeparator = repository?.querySelector<HTMLElement>(
    '.session-repo-owner-separator',
  )
  const name = repository?.querySelector<HTMLElement>('.session-repo-name')

  const getActual = () => ({
    reference: document.querySelector('.reference-card-reference')?.textContent,
    label: repositoryLabelText(repository ?? null),
    title: repository?.title,
    owner: owner?.textContent,
    ownerVisible: (owner?.getBoundingClientRect().width ?? 0) > 0,
    ownerSeparator: ownerSeparator?.textContent,
    ownerSeparatorVisible:
      (ownerSeparator?.getBoundingClientRect().width ?? 0) > 0,
    name: name?.textContent,
    nameFits:
      name !== null &&
      name !== undefined &&
      name.scrollWidth <= name.clientWidth,
    shortened: repository?.classList.contains('is-owner-shortened'),
  })
  expect(getActual()).toEqual({
    reference: 'P2 tq-24',
    label: '…/repository-name',
    title:
      'an-extraordinarily-long-owner-name-for-the-hover-card/repository-name',
    owner: '…',
    ownerVisible: true,
    ownerSeparator: '/',
    ownerSeparatorVisible: true,
    name: 'repository-name',
    nameFits: true,
    shortened: true,
  })
})

it('updates elapsed time without changing the session target', () => {
  const renderWithElapsed = (elapsedSeconds: number) => {
    render(
      <SessionLinkElapsedSecondsContext.Provider
        value={new Map([[linkedSession.id, elapsedSeconds]])}
      >
        <ListedSessionLink open session={linkedSession}>
          sample-session
        </ListedSessionLink>
      </SessionLinkElapsedSecondsContext.Provider>,
    )
  }
  renderWithElapsed(120)

  renderWithElapsed(180)

  expect(cardText()).toBe(expectedCardText.replace('· 2m', '· 3m'))
})

it('opens the session when clicked while the card is visible', async () => {
  const onSelectSession = vi.fn<(id: string) => void>()
  render(
    <ListedSessionLink
      onSelectSession={onSelectSession}
      open
      session={linkedSession}
    >
      sample-session
    </ListedSessionLink>,
  )

  const link = renderedLink()
  await userEvent.click(link)

  const getActual = () => ({
    linkHref: link.getAttribute('href'),
    card: cardText(),
    selectedIds: onSelectSession.mock.calls.map(([id]) => id),
  })
  expect(getActual()).toEqual({
    linkHref:
      '?session=aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa&screen=conversation',
    card: expectedCardText,
    selectedIds: [linkedSession.id],
  })
})

it('shows the card in a sheet on a tap and opens the session from its button', async () => {
  const onSelectSession = vi.fn<(id: string) => void>()
  render(
    <ListedSessionLink
      sheet
      onSelectSession={onSelectSession}
      session={linkedSession}
    >
      sample-session
    </ListedSessionLink>,
  )
  const selectedIds = () => onSelectSession.mock.calls.map(([id]) => id)
  const sheet = () => document.querySelector('[role="dialog"]')

  await act(async () => userEvent.click(renderedLink()))

  const button = sheet()?.querySelector('.reference-card-action > a')
  const tapped = {
    sheet: sheet()?.getAttribute('aria-label'),
    button: button?.textContent,
    card: cardText(),
    selectedIds: selectedIds(),
  }
  if (button === null || button === undefined) {
    throw new Error('Expected the button that opens the session')
  }
  await act(async () => userEvent.click(button))

  const getActual = () => ({
    tapped,
    opened: { sheet: sheet(), selectedIds: selectedIds() },
  })
  expect(getActual()).toEqual({
    tapped: {
      sheet: 'Reference',
      button: 'Open session',
      card: expectedCardText.replace(clickHint, 'Open session'),
      selectedIds: [],
    },
    opened: { sheet: null, selectedIds: [linkedSession.id] },
  })
})

it.each([
  ['Meta', { metaKey: true }],
  ['Control', { ctrlKey: true }],
] as const)('%s-click opens the session in a separate tab', (_, modifiers) => {
  const onSelectSession = vi.fn<(id: string) => void>()
  render(
    <ListedSessionLink
      onSelectSession={onSelectSession}
      session={linkedSession}
    >
      sample-session
    </ListedSessionLink>,
  )

  const link = renderedLink()
  const click = new MouseEvent('click', {
    bubbles: true,
    cancelable: true,
    ...modifiers,
  })
  act(() => {
    link.dispatchEvent(click)
  })

  const getActual = () => ({
    defaultPrevented: click.defaultPrevented,
    selectedIds: onSelectSession.mock.calls.map(([id]) => id),
    target: link.target,
    rel: link.rel,
  })
  expect(getActual()).toEqual({
    defaultPrevented: false,
    selectedIds: [],
    target: '_blank',
    rel: 'noopener noreferrer',
  })
})

it('shows the card when a keyboard user focuses the link', async () => {
  render(
    <ListedSessionLink session={linkedSession}>
      sample-session
    </ListedSessionLink>,
  )

  await act(async () => userEvent.tab())

  expect(cardText()).toBe(expectedCardText)
})

const referencedId = 'bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb'

const closedSession: Session = {
  id: referencedId,
  category: 'done',
  isEnded: true,
  isClosed: true,
  isPaused: false,
  kind: null,
  title: 'Rotate an example bucket',
  preview: null,
  elapsedSeconds: 0,
  updatedAt: '2026-11-09T22:00:00.000Z',
  unread: false,
  task: { id: 'sample-task', number: 51, title: 'Rotate logs', priority: 3 },
  repo: 'sample-org/example-service',
  project: 'example-service',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}

// A reference in text to a session the list does not show.
function renderReference(
  lookup: ReferenceEntry<Session>,
  {
    open = () => undefined,
    retry = () => undefined,
  }: { open?: (id: string) => void; retry?: (id: string) => void } = {},
) {
  render(
    <ReferencedSessionsContext.Provider
      value={{
        store: { ...createReferencedSessionStore(), get: () => lookup, retry },
        open,
      }}
    >
      <SessionLink sessionId={referencedId} titled>
        {referencedId}
      </SessionLink>
    </ReferencedSessionsContext.Provider>,
  )
}

it('describes a closed session as a conversation to read', async () => {
  vi.useFakeTimers({ toFake: ['Date'] })
  vi.setSystemTime(new Date('2026-11-10T00:00:00.000Z'))
  renderReference({ status: 'found', value: closedSession })

  await hover(renderedLink(), 250)

  const getActual = () => ({
    state: renderedLink().querySelector('svg')?.getAttribute('aria-label'),
    text: renderedLink().textContent,
    card: cardText(),
  })
  expect(getActual()).toEqual({
    state: 'Closed',
    text: 'Rotate an example bucket',
    card: [
      'P3 tq-51',
      'sample-org/example-service',
      'sample-org/example-service',
      'Rotate an example bucket',
      'Closed',
      '2h ago',
      'Click to read the conversation',
    ].join(''),
  })
})

it('opens a referenced session through the app', () => {
  const open = vi.fn()
  renderReference({ status: 'found', value: closedSession }, { open })

  act(() => {
    renderedLink().click()
  })

  expect(open.mock.calls).toEqual([[referencedId]])
})

// The view also closes what covers the conversation, such as a new session form,
// but it opens only the sessions of its Inbox, which has no ended ones.
it.each([
  {
    name: 'a listed running session through the view',
    session: linkedSession,
    opened: { app: [], view: [[linkedSession.id]] },
  },
  {
    name: 'a listed session that has ended through the app',
    session: { ...linkedSession, isEnded: true },
    opened: { app: [[linkedSession.id]], view: [] },
  },
])('opens $name', ({ session, opened }) => {
  const open = vi.fn()
  const onSelectSession = vi.fn()
  render(
    <ReferencedSessionsContext.Provider
      value={{ store: createReferencedSessionStore(), open }}
    >
      <MarkdownSessionLinksProvider sessions={[session]}>
        <SessionLink sessionId={session.id} onSelectSession={onSelectSession}>
          {session.id}
        </SessionLink>
      </MarkdownSessionLinksProvider>
    </ReferencedSessionsContext.Provider>,
  )

  act(() => {
    renderedLink().click()
  })

  const getActual = () => ({
    app: open.mock.calls,
    view: onSelectSession.mock.calls,
  })
  expect(getActual()).toEqual(opened)
})

it('looks up a failed session again when its card is shown', async () => {
  const retry = vi.fn()
  renderReference({ status: 'failed' }, { retry })

  await hover(renderedLink(), 250)

  const getActual = () => ({
    retried: retry.mock.calls,
    text: renderedLink().textContent,
    card: cardText(),
  })
  expect(getActual()).toEqual({
    retried: [[referencedId]],
    text: 'bbbbbbbb',
    card: [
      'bbbbbbbb',
      'Could not load the details',
      'Hover again to retry. The link still works.',
      clickHint,
    ].join(''),
  })
})

it('leaves a reference with no record as written', () => {
  renderReference({ status: 'missing' })

  const getActual = () => ({
    links: container.querySelectorAll('a').length,
    text: container.textContent,
  })
  expect(getActual()).toEqual({ links: 0, text: referencedId })
})
