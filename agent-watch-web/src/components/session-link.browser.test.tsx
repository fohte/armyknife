import { act, type ReactNode } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { getCommandPaletteShortcut } from '#command-palette-shortcut'
import { SessionElapsedStartedAtProvider } from '#components/session-elapsed-context'
import { SessionLink } from '#components/session-link'
import { SessionLinkElapsedSecondsContext } from '#components/session-link-elapsed-seconds'
import type { SessionLinkTarget } from '#types'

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
const expectedCard = {
  reference: 'P2 tq-24',
  repository: 'sample-org/example-service',
  title: 'Inspect an example workflow',
  state: 'Plan',
  detail: 'Review the sample configuration. · 2m',
  hint: `Click to open · ${openBesideModifier}-click to open beside`,
}

function repositoryLabelText(container: ParentNode | null) {
  return container?.querySelector('.session-repo-label')?.textContent ?? null
}

function cardContent() {
  const card = document.querySelector('.reference-card')
  const text = (selector: string) =>
    card?.querySelector(selector)?.textContent ?? null
  return {
    reference: text('.reference-card-reference'),
    repository: repositoryLabelText(card),
    title: text('.reference-card-title'),
    state: text('.reference-card-state > strong'),
    detail: text('.reference-card-meta'),
    hint: text('.reference-card-hint'),
  }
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

it('updates the linked session elapsed label from the shared clock', async () => {
  vi.useFakeTimers()
  vi.setSystemTime(new Date('2026-11-10T00:00:00.000Z'))
  render(
    <SessionElapsedStartedAtProvider value={Date.now()}>
      <SessionLink open session={linkedSession}>
        sample-session
      </SessionLink>
    </SessionElapsedStartedAtProvider>,
  )
  const before = cardContent().detail

  await act(async () => {
    await vi.advanceTimersByTimeAsync(1_000)
  })

  const getActual = () => ({ before, after: cardContent().detail })
  expect(getActual()).toEqual({
    before: 'Review the sample configuration. · 2m',
    after: 'Review the sample configuration. · 2m 1s',
  })
})

it('shows session details on hover', async () => {
  render(<SessionLink session={linkedSession}>sample-session</SessionLink>)

  const link = renderedLink()
  await hover(link, 250)

  const getActual = () => ({
    linkClass: link.className,
    linkHref: link.getAttribute('href'),
    linkText: link.textContent,
    stateColor: document.querySelector<HTMLElement>(
      '.reference-card-state > strong',
    )?.style.color,
    card: cardContent(),
  })
  expect(getActual()).toEqual({
    linkClass: 'reference-link',
    linkHref: '?session=aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa',
    linkText: 'sample-session',
    stateColor: 'var(--aw-color-warning)',
    card: expectedCard,
  })
})

it('keeps the card open while the pointer is over it', async () => {
  render(<SessionLink session={linkedSession}>sample-session</SessionLink>)
  await hover(renderedLink(), 250)

  const card = document.querySelector('.reference-card')
  if (card === null) throw new Error('Expected the session detail card')
  await hover(card, 50)

  expect(cardContent()).toEqual(expectedCard)
})

it.each([
  ['the session title', linkedSession.title, 'Inspect an example workflow'],
  ['the start of the ID for an untitled session', '', 'aaaaaaaa'],
])('titled link shows the state icon and %s', (_, title, text) => {
  render(
    <SessionLink titled session={{ ...linkedSession, title }}>
      sample-session
    </SessionLink>,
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
    <SessionLink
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
    </SessionLink>,
  )

  expect(cardContent()).toEqual({
    reference: 'aaaaaaaa',
    repository: null,
    title: 'Inspect an example workflow',
    state: 'Stopped',
    detail: '',
    hint: `Click to open · ${openBesideModifier}-click to open beside`,
  })
})

it('shortens a long repository owner while keeping its name visible', async () => {
  render(
    <SessionLink
      open
      session={{
        ...linkedSession,
        repo: 'an-extraordinarily-long-owner-name-for-the-hover-card/repository-name',
      }}
    >
      sample-session
    </SessionLink>,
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
    reference: cardContent().reference,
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
        <SessionLink open session={linkedSession}>
          sample-session
        </SessionLink>
      </SessionLinkElapsedSecondsContext.Provider>,
    )
  }
  renderWithElapsed(120)

  renderWithElapsed(180)

  expect(cardContent()).toEqual({
    ...expectedCard,
    detail: 'Review the sample configuration. · 3m',
  })
})

it('opens the session when clicked while the card is visible', async () => {
  const onSelectSession = vi.fn<(id: string) => void>()
  render(
    <SessionLink onSelectSession={onSelectSession} open session={linkedSession}>
      sample-session
    </SessionLink>,
  )

  const link = renderedLink()
  await userEvent.click(link)

  const getActual = () => ({
    linkHref: link.getAttribute('href'),
    card: cardContent(),
    selectedIds: onSelectSession.mock.calls.map(([id]) => id),
  })
  expect(getActual()).toEqual({
    linkHref: '?session=aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa',
    card: expectedCard,
    selectedIds: [linkedSession.id],
  })
})

it('shows the card in a sheet on a tap and opens the session from its button', async () => {
  const onSelectSession = vi.fn<(id: string) => void>()
  render(
    <SessionLink
      sheet
      onSelectSession={onSelectSession}
      session={linkedSession}
    >
      sample-session
    </SessionLink>,
  )
  const selectedIds = () => onSelectSession.mock.calls.map(([id]) => id)
  const sheet = () => document.querySelector('[role="dialog"]')

  await act(async () => userEvent.click(renderedLink()))

  const button = sheet()?.querySelector('.reference-card-action > a')
  const tapped = {
    sheet: sheet()?.getAttribute('aria-label'),
    button: button?.textContent,
    card: cardContent(),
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
      card: { ...expectedCard, hint: null },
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
    <SessionLink onSelectSession={onSelectSession} session={linkedSession}>
      sample-session
    </SessionLink>,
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
  render(<SessionLink session={linkedSession}>sample-session</SessionLink>)

  await act(async () => userEvent.tab())

  expect(cardContent()).toEqual(expectedCard)
})
