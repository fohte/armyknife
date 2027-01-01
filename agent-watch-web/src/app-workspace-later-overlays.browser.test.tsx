import { useRef } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, onTestFinished, vi } from 'vitest'
import { page, userEvent } from 'vitest/browser'

import { AppWorkspaceLaterOverlays } from '#app-workspace-later-overlays'
import type { SavedWait } from '#components/wait-condition-text'
import type { Session } from '#types'
import { useWaitPalette } from '#use-wait-palette'

const firstUrl = 'https://github.com/sample-org/paper-boat/pull/821'
const secondUrl = 'https://github.com/sample-org/paper-boat/pull/822'

const session: Session = {
  id: 'session-imaginary',
  workType: null,
  category: 'needs_action',
  isPaused: false,
  kind: 'Question',
  title: 'Prepare an imaginary announcement',
  preview: null,
  elapsedSeconds: 8,
  unread: false,
  task: {
    id: 'task-imaginary-launch',
    number: 52,
    title: 'Prepare a fictional launch',
    priority: null,
  },
  repo: 'sample-org/paper-boat',
  project: 'paper-boat',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}
const sessions = [session]
const recentSessionIds: string[] = []

const onSubmit = vi.fn<(targets: readonly string[], saved: SavedWait) => void>()
const onClose = vi.fn<() => void>()
const noop = () => undefined

function Palette({ isMobile }: { isMobile: boolean }) {
  const waitPalette = useWaitPalette({
    sessionId: session.id,
    sessions,
    recentSessionIds,
  })
  const mainFocusRef = useRef<HTMLElement>(null)
  const laterSubmissionInFlight = useRef(false)
  return (
    <AppWorkspaceLaterOverlays
      isMobile={isMobile}
      laterMutationPending={false}
      laterSession={session}
      laterSubmissionInFlight={laterSubmissionInFlight}
      laterTimes={null}
      laterTimesError={false}
      mainFocusRef={mainFocusRef}
      onBackNow={noop}
      onCancel={noop}
      onCloseWaitPalette={onClose}
      onOpenWaitPalette={noop}
      onSelectLater={noop}
      onSubmitWaitForTargets={onSubmit}
      waitPalette={waitPalette}
      waitPaletteOpen
      waitPaletteSubmissionError={null}
    />
  )
}

let container: HTMLDivElement
let root: Root

function find(selector: string) {
  const element = container.querySelector<HTMLElement>(selector)
  if (element === null) throw new Error(`${selector} was not rendered`)
  return element
}

const row = (url: string) => find(`[data-candidate-id="pull_request:${url}"]`)
const trigger = () => find('.wait-condition-trigger')
const search = () => find('input[role="combobox"]')

async function chooseApproved() {
  await userEvent.click(trigger())
  await userEvent.click(find('[role="menuitemradio"][aria-checked="false"]'))
}

function view() {
  return {
    summary:
      container.querySelector('.wait-palette-summary p')?.textContent ?? null,
    descriptions: Array.from(
      container.querySelectorAll('.wait-palette-row-detail'),
      (detail) => detail.textContent,
    ),
  }
}

function focus() {
  const active = document.activeElement
  return {
    focused:
      active?.getAttribute('role') === 'combobox'
        ? 'search'
        : (active?.getAttribute('aria-label') ?? active?.textContent),
    menuOpen: container.querySelector('[role="menu"]') !== null,
    cancels: onClose.mock.calls.length,
  }
}

const pullRequest = (reference: string) => ({
  kind: 'pull_request',
  reference,
  title: 'Publish an imaginary update',
  state: 'open',
  isResolved: false,
})

const otherTask = {
  kind: 'task',
  reference: 'task-imaginary-other',
  number: 58,
  title: 'Water the fictional plants',
  state: 'open',
  isResolved: false,
}

async function renderPalette({
  isMobile = false,
  related = [pullRequest(firstUrl), pullRequest(secondUrl)],
}: { isMobile?: boolean; related?: object[] } = {}) {
  vi.stubGlobal('fetch', () =>
    Promise.resolve(
      new Response(JSON.stringify({ related, search: [] }), {
        headers: { 'Content-Type': 'application/json' },
      }),
    ),
  )
  root.render(<Palette isMobile={isMobile} />)
  await vi.waitFor(() => {
    row(firstUrl)
  })
}

beforeEach(() => {
  onSubmit.mockClear()
  onClose.mockClear()
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
})

afterEach(() => {
  root.unmount()
  container.remove()
  vi.unstubAllGlobals()
})

it('sends only the pull request set to approved with the approval prefix', async () => {
  await renderPalette()
  await userEvent.click(row(firstUrl))
  await userEvent.click(row(secondUrl))
  await chooseApproved()
  const shown = view()
  await userEvent.click(find('.wait-palette-wait'))

  const snapshot = () => ({ shown, submitted: onSubmit.mock.calls })
  expect(snapshot()).toEqual({
    shown: {
      summary: 'Waits until PR #821 is approved and PR #822 is merged',
      descriptions: [
        'PR · waits until it is approved',
        'PR · waits until it is merged',
      ],
    },
    submitted: [
      [
        [`approved:${firstUrl}`, secondUrl],
        {
          conditions: 'PR #821 is approved and PR #822 is merged',
          sessions: 'tq-52 · 1 session',
        },
      ],
    ],
  })
})

it('waits for a merge again after a pull request is picked again', async () => {
  await renderPalette()
  await userEvent.click(row(firstUrl))
  await chooseApproved()
  await userEvent.click(row(firstUrl))
  await userEvent.click(row(firstUrl))

  expect(view()).toEqual({
    summary: 'Waits until PR #821 is merged',
    descriptions: [
      'PR · waits until it is merged',
      'PR · waits until it is merged',
    ],
  })
})

it('keeps the focus in the dialog when the trigger closes the menu', async () => {
  await renderPalette()
  await userEvent.click(row(firstUrl))
  await userEvent.click(trigger())
  await userEvent.click(trigger())

  expect(focus()).toEqual({
    focused: 'Wait until PR #821 is merged',
    menuOpen: false,
    cancels: 0,
  })
})

it('changes and submits the condition from the keyboard', async () => {
  await renderPalette()
  await userEvent.click(row(firstUrl))
  search().focus()

  await userEvent.keyboard('{Shift>}{Tab}{/Shift}')
  const onTrigger = focus()
  await userEvent.keyboard('{Enter}')
  const onOpen = focus()
  await userEvent.keyboard('{ArrowDown}{Enter}')
  const onChosen = focus()
  await userEvent.keyboard('{Escape}')
  const onEscapeFromTrigger = focus()
  await userEvent.keyboard('{Shift>}{Tab}{/Shift}{Enter}{Escape}')
  const onEscapeFromMenu = focus()
  await userEvent.keyboard('{Shift>}{Tab}{/Shift}{Enter}')
  await userEvent.keyboard('{Meta>}{Enter}{/Meta}')

  const inSearch = { focused: 'search', menuOpen: false, cancels: 0 }
  const snapshot = () => ({
    onTrigger,
    onOpen,
    onChosen,
    onEscapeFromTrigger,
    onEscapeFromMenu,
    submitted: onSubmit.mock.calls,
  })
  expect(snapshot()).toEqual({
    onTrigger: {
      focused: 'Wait until PR #821 is merged',
      menuOpen: false,
      cancels: 0,
    },
    onOpen: { focused: 'merged', menuOpen: true, cancels: 0 },
    onChosen: {
      focused: 'Wait until PR #821 is approved',
      menuOpen: false,
      cancels: 0,
    },
    onEscapeFromTrigger: inSearch,
    onEscapeFromMenu: inSearch,
    submitted: [
      [
        [`approved:${firstUrl}`],
        { conditions: 'PR #821 is approved', sessions: 'tq-52 · 1 session' },
      ],
    ],
  })
})

it.each([
  {
    name: 'opens the menu from the left edge of its trigger',
    isMobile: false,
    width: 1000,
    alignedToTrigger: true,
  },
  {
    name: 'moves the menu left to keep it inside a phone-wide dialog',
    isMobile: true,
    width: 390,
    alignedToTrigger: false,
  },
])('$name', async ({ isMobile, width, alignedToTrigger }) => {
  const { innerWidth, innerHeight } = window
  onTestFinished(() => page.viewport(innerWidth, innerHeight))
  await page.viewport(width, 844)
  await renderPalette({
    isMobile,
    related: [otherTask, pullRequest(firstUrl)],
  })
  await userEvent.click(find('[data-candidate-id="task:task-imaginary-other"]'))
  await userEvent.click(row(firstUrl))
  await userEvent.click(trigger())

  const dialog = find('.wait-palette')
  const bounds = dialog.getBoundingClientRect()
  const menu = find('[role="menu"]').getBoundingClientRect()
  const snapshot = () => ({
    alignedToTrigger:
      Math.abs(menu.left - trigger().getBoundingClientRect().left) < 1,
    inside: menu.left >= bounds.left && menu.right < bounds.right + 1,
    scrollLeft: dialog.scrollLeft,
  })
  expect(snapshot()).toEqual({ alignedToTrigger, inside: true, scrollLeft: 0 })
})

it('drops the tasks of the previous input while the next search runs', async () => {
  await renderPalette()
  const requested: (string | null)[] = []
  vi.stubGlobal('fetch', (url: string) => {
    const query = new URL(url, window.location.origin).searchParams.get('q')
    requested.push(query)
    if (query !== 'water') return new Promise<Response>(() => undefined)
    return Promise.resolve(
      new Response(JSON.stringify({ related: [], search: [otherTask] }), {
        headers: { 'Content-Type': 'application/json' },
      }),
    )
  })
  const rows = () =>
    Array.from(container.querySelectorAll('[data-candidate-id]'), (element) =>
      element.getAttribute('data-candidate-id'),
    )
  await userEvent.fill(search(), 'ｗａｔｅｒ')
  await vi.waitFor(() => {
    find('[data-candidate-id="task:task-imaginary-other"]')
  })
  const found = rows()
  await userEvent.fill(search(), 'kite')
  await vi.waitFor(() => {
    if (!requested.includes('kite')) throw new Error('kite was not searched')
  })

  const snapshot = () => ({ found, next: rows(), requested })
  expect(snapshot()).toEqual({
    found: ['task:task-imaginary-other'],
    next: [],
    requested: ['water', 'kite'],
  })
})
