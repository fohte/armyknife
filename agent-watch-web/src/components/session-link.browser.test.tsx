import { act } from 'react'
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
  engine: 'claude',
  workType: 'PM',
  kind: 'Plan',
  title: 'Inspect an example workflow',
  preview: 'Review the sample configuration.',
  elapsedSeconds: 120,
  task: {
    id: 'sample-task',
    number: 24,
    title: 'Inspect the example workflow',
    priority: 2,
  },
  linkedTaskCount: 3,
  repo: 'sample-org/example-service',
}
const openBesideModifier =
  getCommandPaletteShortcut(navigator.platform).modifier === 'metaKey'
    ? '⌘'
    : 'Ctrl'
const expectedCardText =
  `Inspect an example workflowPM · claudePlan · Review the sample configuration. · 2m` +
  `P2 #24Inspect the example workflow +2…/example-service` +
  `Click to open · ${openBesideModifier}-click to open beside`

function repositoryLabelText(container: ParentNode | null) {
  return container?.querySelector('.session-repo-label')?.textContent ?? null
}

function sessionLinkCardText(card: ParentNode | null) {
  return [
    card?.querySelector('.session-link-card-heading')?.textContent,
    card?.querySelector('.session-link-card-status')?.textContent,
    card?.querySelector('.session-link-card-task-row')?.textContent,
    repositoryLabelText(card),
    card?.querySelector('.session-link-card-hint')?.textContent,
  ]
    .filter((text): text is string => text !== null && text !== undefined)
    .join('')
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

it('updates the linked session elapsed label from the shared clock', async () => {
  vi.useFakeTimers()
  vi.setSystemTime(new Date('2026-11-10T00:00:00.000Z'))
  const startedAt = Date.now()
  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionElapsedStartedAtProvider value={startedAt}>
        <SessionLink open session={linkedSession}>
          sample-session
        </SessionLink>
      </SessionElapsedStartedAtProvider>,
    )
  })
  const before =
    document.querySelector('.session-link-card-status')?.textContent ?? null

  await act(async () => {
    await vi.advanceTimersByTimeAsync(1_000)
  })

  const snapshot = () => ({
    before,
    after:
      document.querySelector('.session-link-card-status')?.textContent ?? null,
  })
  expect(snapshot()).toEqual({
    before: 'Plan · Review the sample configuration. · 2m',
    after: 'Plan · Review the sample configuration. · 2m 1s',
  })
})

it('shows session details on hover', async () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionLink session={linkedSession}>sample-session</SessionLink>,
    )
  })

  const link = container.querySelector('a')
  if (link === null) throw new Error('Expected a session link')
  await act(async () => {
    await userEvent.hover(link)
    await new Promise((resolve) => setTimeout(resolve, 250))
  })

  const card = document.querySelector('.session-link-card')
  const getActual = () => ({
    linkClass: link.className,
    linkHref: link.getAttribute('href'),
    cardText: sessionLinkCardText(card),
    kind:
      card
        ?.querySelector('.session-link-card-kind')
        ?.getAttribute('data-session-kind') ?? null,
  })
  expect(getActual()).toEqual({
    linkClass: 'session-link-trigger',
    linkHref: '?session=aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa',
    cardText: expectedCardText,
    kind: 'plan',
  })
})

it('keeps the card open while the pointer is over it', async () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionLink session={linkedSession}>sample-session</SessionLink>,
    )
  })

  const link = container.querySelector('a')
  if (link === null) throw new Error('Expected a session link')
  await act(async () => {
    await userEvent.hover(link)
    await new Promise((resolve) => setTimeout(resolve, 250))
  })

  const card = document.querySelector('.session-link-card')
  if (card === null) throw new Error('Expected the session detail card')
  await act(async () => {
    await userEvent.hover(card)
    await new Promise((resolve) => setTimeout(resolve, 50))
  })

  expect(
    sessionLinkCardText(document.querySelector('.session-link-card')),
  ).toBe(expectedCardText)
})

it('hides unavailable session details', () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionLink
        open
        session={{
          ...linkedSession,
          engine: undefined,
          workType: null,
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
  })

  const card = document.querySelector('.session-link-card')
  const getActual = () => ({
    heading:
      card?.querySelector('.session-link-card-heading')?.textContent ?? null,
    status:
      card?.querySelector('.session-link-card-status')?.textContent ?? null,
    task:
      card?.querySelector('.session-link-card-task-row')?.textContent ?? null,
    repo: repositoryLabelText(
      card?.querySelector('.session-link-card-repo') ?? null,
    ),
    hint: card?.querySelector('.session-link-card-hint')?.textContent ?? null,
  })
  expect(getActual()).toEqual({
    heading: 'Inspect an example workflow',
    status: null,
    task: null,
    repo: null,
    hint: `Click to open · ${openBesideModifier}-click to open beside`,
  })
})

it('shortens a long repository owner while keeping its name visible', async () => {
  root = createRoot(container)
  act(() => {
    root?.render(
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
  })
  await act(async () => {
    await new Promise<void>((resolve) => {
      requestAnimationFrame(() => {
        requestAnimationFrame(() => {
          resolve()
        })
      })
    })
  })

  const footer = document.querySelector<HTMLElement>(
    '.session-link-card-footer-row',
  )
  const repository = footer?.querySelector<HTMLElement>(
    '.session-link-card-repo',
  )
  const owner = repository?.querySelector<HTMLElement>('.session-repo-owner')
  const ownerSeparator = repository?.querySelector<HTMLElement>(
    '.session-repo-owner-separator',
  )
  const name = repository?.querySelector<HTMLElement>('.session-repo-name')
  const task = footer?.querySelector('.session-link-card-task-row')
  const snapshot = () => ({
    footerChildren: Array.from(footer?.children ?? []).map((child) => ({
      role: child.classList.contains('session-link-card-task-row')
        ? 'task'
        : 'repository',
      text: child.classList.contains('session-link-card-task-row')
        ? child.textContent
        : repositoryLabelText(child),
    })),
    repository: {
      label: repository?.querySelector('.session-repo-label')?.textContent,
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
    },
    task: task?.textContent,
  })

  expect(snapshot()).toEqual({
    footerChildren: [
      { role: 'task', text: 'P2 #24Inspect the example workflow +2' },
      { role: 'repository', text: '…/repository-name' },
    ],
    repository: {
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
    },
    task: 'P2 #24Inspect the example workflow +2',
  })
})

it('updates elapsed time without changing the session target', () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionLinkElapsedSecondsContext.Provider
        value={new Map([[linkedSession.id, 120]])}
      >
        <SessionLink open session={linkedSession}>
          sample-session
        </SessionLink>
      </SessionLinkElapsedSecondsContext.Provider>,
    )
  })

  act(() => {
    root?.render(
      <SessionLinkElapsedSecondsContext.Provider
        value={new Map([[linkedSession.id, 180]])}
      >
        <SessionLink open session={linkedSession}>
          sample-session
        </SessionLink>
      </SessionLinkElapsedSecondsContext.Provider>,
    )
  })

  const getActual = () => ({
    status:
      document.querySelector('.session-link-card-status')?.textContent ?? null,
    details:
      document.querySelector('.session-link-card-status-details')
        ?.textContent ?? null,
  })
  expect(getActual()).toEqual({
    status: 'Plan · Review the sample configuration. · 3m',
    details: ' · Review the sample configuration. · 3m',
  })
})

it('omits the task row when no tq task is linked', () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionLink open session={{ ...linkedSession, task: null }}>
        sample-session
      </SessionLink>,
    )
  })

  const getActual = () => ({
    task:
      document.querySelector('.session-link-card-task-row')?.textContent ??
      null,
    repo: repositoryLabelText(
      document.querySelector('.session-link-card-repo'),
    ),
  })
  expect(getActual()).toEqual({
    task: null,
    repo: '…/example-service',
  })
})

it('opens the session when clicked while the card is visible', async () => {
  const onSelectSession = vi.fn<(id: string) => void>()
  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionLink
        onSelectSession={onSelectSession}
        open
        session={linkedSession}
      >
        sample-session
      </SessionLink>,
    )
  })

  const link = container.querySelector('a')
  if (link === null) throw new Error('Expected a session link')
  await userEvent.click(link)

  const getActual = () => ({
    linkHref: link.getAttribute('href'),
    cardText: sessionLinkCardText(document.querySelector('.session-link-card')),
    selectedIds: onSelectSession.mock.calls.map(([id]) => id),
  })
  expect(getActual()).toEqual({
    linkHref: '?session=aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa',
    cardText: expectedCardText,
    selectedIds: [linkedSession.id],
  })
})

it.each([
  ['Meta', { metaKey: true }],
  ['Control', { ctrlKey: true }],
] as const)('%s-click opens the session in a separate tab', (_, modifiers) => {
  root = createRoot(container)
  const onSelectSession = vi.fn<(id: string) => void>()

  act(() => {
    root?.render(
      <SessionLink onSelectSession={onSelectSession} session={linkedSession}>
        sample-session
      </SessionLink>,
    )
  })

  const link = container.querySelector('a')
  if (link === null) throw new Error('Expected a session link')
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
  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionLink session={linkedSession}>sample-session</SessionLink>,
    )
  })

  const link = container.querySelector('a')
  if (link === null) throw new Error('Expected a session link')
  await act(async () => userEvent.tab())

  expect(
    sessionLinkCardText(document.querySelector('.session-link-card')),
  ).toBe(expectedCardText)
})
