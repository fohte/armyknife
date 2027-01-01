import '#index.css'

import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { NewSessionPanel } from '#components/new-session-panel'
import type { LaunchSessionRequest, SessionDirectory } from '#new-session-api'
import {
  decodeNewSessionDraft,
  emptyNewSessionDraftFields,
  encodeNewSessionDraft,
  NEW_SESSION_DRAFT_STORAGE_KEY,
} from '#new-session-draft'
import { exampleModelOptions } from '#new-session-story-fixtures.test'
import { type NewSessionState, useNewSession } from '#use-new-session'

type Access = 'allowed' | 'denied' | 'failed' | 'pending'
type Place = { place: 'pane' | 'palette'; isMobile: boolean }

const service: SessionDirectory = {
  path: '/Users/example/work/service',
  source: 'recent',
}
const handbook: SessionDirectory = {
  path: '/Users/example/work/handbook',
  source: 'repo',
}
const scratch: SessionDirectory = {
  path: '/Users/example/work/scratch',
  source: 'path',
}
const pane: Place = { place: 'pane', isMobile: false }

const onNote =
  'This session may merge PRs and submit without human review in work/service. Child sessions it launches while vibe mode is on inherit it.'
const deniedNote =
  'work/scratch does not allow vibe mode. Change the repository setting to allow it.'
const turnedOffNote = 'Turned off vibe mode: work/scratch does not allow it.'
const failedNote =
  'Could not check whether work/service allows vibe mode. Starts with vibe mode off.'

let container: HTMLDivElement
let root: Root | null = null
let currentState: NewSessionState | null = null
let access: Record<string, Access> = {}
let pendingChecks = new Map<string, (allowed: boolean) => void>()
let requests: LaunchSessionRequest[] = []
let closed = 0

function Harness({ place, isMobile, active }: Place & { active: boolean }) {
  const state = useNewSession(active)
  currentState = state
  if (!active) return null
  return (
    <NewSessionPanel
      {...(place === 'palette'
        ? { place, onOpenForm: () => undefined }
        : { place })}
      isMobile={isMobile}
      onClose={() => {
        closed += 1
      }}
      onStart={(request) => {
        requests.push(request)
      }}
      state={state}
    />
  )
}

function json(body: unknown, status = 200) {
  return Promise.resolve(Response.json(body, { status }))
}

function fakeApi(input: RequestInfo | URL) {
  const url = new URL(
    input instanceof Request ? input.url : input,
    window.location.href,
  )
  if (url.pathname === '/api/model-options') return json(exampleModelOptions)
  if (url.pathname === '/api/directories') return json({ directories: [] })
  if (url.pathname !== '/api/vibe-access') return json({ skills: [] })
  const directory = url.searchParams.get('directory') ?? ''
  const answer = access[directory] ?? 'allowed'
  if (answer === 'failed') return json({ error: 'Fixture failure' }, 503)
  if (answer !== 'pending') return json({ allowed: answer === 'allowed' })
  return new Promise<Response>((resolve) => {
    pendingChecks.set(directory, (allowed) => {
      resolve(Response.json({ allowed }))
    })
  })
}

function storeDraft(directory: SessionDirectory, vibe: boolean) {
  window.localStorage.setItem(
    NEW_SESSION_DRAFT_STORAGE_KEY,
    encodeNewSessionDraft(
      { ...emptyNewSessionDraftFields(), directory, vibe },
      '2026-05-06T12:03:00.000Z',
    ),
  )
}

const settle = () =>
  act(async () => {
    await new Promise((resolve) => window.setTimeout(resolve, 10))
  })

async function render(
  options: Partial<Place> & {
    directory?: SessionDirectory
    vibe?: boolean
  } = {},
) {
  const { directory = service, vibe = false, ...place } = options
  storeDraft(directory, vibe)
  root = createRoot(container)
  await rerender({ ...pane, ...place }, true)
}

async function rerender(place: Place, active: boolean) {
  act(() => root?.render(<Harness {...place} active={active} />))
  await settle()
}

function requireElement(selector: string): HTMLElement {
  // The note is portaled out of the container.
  const element = document.querySelector<HTMLElement>(selector)
  if (element === null) throw new Error(`Expected element: ${selector}`)
  return element
}

async function click(selector: string) {
  await act(async () => {
    await userEvent.click(requireElement(selector))
  })
  await settle()
}

const pressVibe = () => click('[aria-label="Vibe mode"]')

async function press(keys: string) {
  await act(async () => {
    await userEvent.keyboard(keys)
  })
  await settle()
}

function keyboardView() {
  const focused = document.activeElement
  return {
    focused: focused?.getAttribute('aria-label') ?? focused?.textContent,
    note:
      document.querySelector('.new-session-vibe-note p')?.textContent ?? null,
    hints: Array.from(
      container.querySelectorAll('.new-session-panel-key-hints span'),
      (hint) => hint.textContent,
    ),
  }
}

async function choose(directory: SessionDirectory) {
  act(() => currentState?.chooseDirectory(directory))
  await settle()
}

function view() {
  const button = requireElement('[aria-label="Vibe mode"]')
  const stored = window.localStorage.getItem(NEW_SESSION_DRAFT_STORAGE_KEY)
  return {
    label: button.textContent,
    pressed: button.getAttribute('aria-pressed'),
    note:
      document.querySelector('.new-session-vibe-note p')?.textContent ?? null,
    saved: decodeNewSessionDraft(stored ?? '')?.vibe ?? false,
  }
}

const clickStart = () => click('[aria-label="Start session"]')

// What the button showed when the session was started, and what was requested.
async function start() {
  const shown = view()
  await clickStart()
  return { shown, requests }
}

const off = { label: 'Vibe off', pressed: 'false', note: null, saved: false }
const on = { label: 'Vibe on', pressed: 'true', note: null, saved: true }

const request = {
  directory: service.path,
  engine: 'claude',
  worktree: false,
  initialMessage: '',
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  window.localStorage.removeItem(NEW_SESSION_DRAFT_STORAGE_KEY)
  container = document.createElement('div')
  document.body.append(container)
  access = { [scratch.path]: 'denied' }
  pendingChecks = new Map()
  requests = []
  closed = 0
  vi.stubGlobal('fetch', vi.fn<typeof fetch>(fakeApi))
  vi.spyOn(console, 'warn').mockImplementation(() => undefined)
})

afterEach(() => {
  act(() => currentState?.reset())
  act(() => root?.unmount())
  root = null
  currentState = null
  window.localStorage.removeItem(NEW_SESSION_DRAFT_STORAGE_KEY)
  container.remove()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

const places: (Place & { name: string })[] = [
  { name: 'PC', ...pane },
  { name: 'iPhone', place: 'pane', isMobile: true },
  { name: 'palette', place: 'palette', isMobile: false },
]

it.each(places)(
  'starts in vibe mode after it is turned on: $name',
  async ({ place, isMobile }) => {
    await render({ place, isMobile })
    await pressVibe()

    expect(await start()).toEqual({
      shown: { ...on, note: onNote },
      requests: [{ ...request, vibe: true }],
    })
  },
)

it.each(places)(
  'starts without vibe when it is not chosen: $name',
  async ({ place, isMobile }) => {
    await render({ place, isMobile })

    expect(await start()).toEqual({ shown: off, requests: [request] })
  },
)

it('turns off again on a second press', async () => {
  await render()
  await pressVibe()
  await pressVibe()

  expect(await start()).toEqual({ shown: off, requests: [request] })
})

it.each([
  {
    name: 'a repository that does not allow it',
    answer: 'denied' as const,
    note: 'work/service does not allow vibe mode. Change the repository setting to allow it.',
  },
  { name: 'a pending check', answer: 'pending' as const, note: null },
  { name: 'a failed check', answer: 'failed' as const, note: failedNote },
])('cannot be turned on with $name', async ({ answer, note }) => {
  access[service.path] = answer
  await render()
  await pressVibe()

  expect(await start()).toEqual({
    shown: { ...off, note },
    requests: [request],
  })
})

it.each([
  { name: 'pending', answer: 'pending' as const },
  { name: 'failed', answer: 'failed' as const },
])(
  'keeps the saved choice but starts without vibe while the check is $name',
  async ({ answer }) => {
    access[service.path] = answer
    await render({ vibe: true })

    expect(await start()).toEqual({
      shown: { ...off, saved: true },
      requests: [request],
    })
  },
)

it('turns off in a repository that does not allow it and stays off', async () => {
  await render()
  await pressVibe()
  await choose(scratch)
  const denied = view()
  await choose(service)
  const back = view()
  const outcome = () => ({ denied, back })

  expect(outcome()).toEqual({
    denied: { ...off, note: turnedOffNote },
    back: off,
  })
})

it('says why when pressed in a repository that does not allow it', async () => {
  await render({ directory: scratch })
  await pressVibe()

  expect(view()).toEqual({ ...off, note: deniedNote })
})

it('stays on between repositories that allow it', async () => {
  await render()
  await pressVibe()
  await choose(handbook)

  expect(view()).toEqual(on)
})

it('ignores the answer for a directory that is no longer chosen', async () => {
  access[service.path] = 'pending'
  await render({ vibe: true })
  await choose(handbook)
  act(() => pendingChecks.get(service.path)?.(false))
  await settle()

  expect(view()).toEqual(on)
})

it('turns the saved choice back on when Retry finds it allowed', async () => {
  access[service.path] = 'failed'
  await render({ vibe: true })
  await pressVibe()
  const failed = view()
  access[service.path] = 'allowed'
  await click('.new-session-vibe-note button')
  const retried = view()
  const outcome = () => ({ failed, retried })

  expect(outcome()).toEqual({
    failed: { ...off, note: failedNote, saved: true },
    retried: on,
  })
})

it('reaches Retry with Tab and returns focus to the button', async () => {
  access[service.path] = 'failed'
  await render()
  act(() => {
    requireElement('[aria-label="Vibe mode"]').focus()
  })
  await press('{Enter}')
  const opened = keyboardView()
  await press('{Tab}')
  const tabbed = keyboardView()
  access[service.path] = 'allowed'
  await press('{Enter}')
  const retried = keyboardView()
  const outcome = () => ({ opened, tabbed, retried })
  const retryHints = ['Tab Retry', 'Esc Close']

  expect(outcome()).toEqual({
    opened: { focused: 'Vibe mode', note: failedNote, hints: retryHints },
    tabbed: { focused: 'Retry', note: failedNote, hints: retryHints },
    retried: {
      focused: 'Vibe mode',
      note: null,
      hints: ['Tab Next field', 'Esc Close'],
    },
  })
})

it.each([
  { name: 'an allowed', directory: service, expected: on },
  {
    name: 'a no longer allowed',
    directory: scratch,
    expected: { ...off, note: turnedOffNote },
  },
])('restores a draft of $name repository', async ({ directory, expected }) => {
  await render({ directory, vibe: true })

  expect(view()).toEqual(expected)
})

it('checks again when the same draft is reopened', async () => {
  await render({ vibe: true })
  await rerender(pane, false)
  access[service.path] = 'denied'
  await rerender(pane, true)

  expect(view()).toEqual({
    ...off,
    note: 'Turned off vibe mode: work/service does not allow it.',
  })
})

it('goes back to off on Clear', async () => {
  await render()
  await pressVibe()
  await rerender(pane, false)
  await rerender(pane, true)
  await click('.new-session-restored-notice button')
  await choose(service)

  expect(view()).toEqual(off)
})

it.each([
  {
    name: 'a press elsewhere',
    dismiss: () => click('.directory-field-label'),
  },
  { name: 'Escape', dismiss: () => press('{Escape}') },
])('closes only the note on $name', async ({ dismiss }) => {
  await render()
  await pressVibe()
  await dismiss()
  const outcome = () => ({ ...view(), closed })

  await vi.waitFor(() => {
    expect(outcome()).toEqual({ ...on, closed: 0 })
  })
})

// The focus stays in the message field, so only the key itself can close it.
it.each([
  { name: 'typing a character', keys: 'a' },
  { name: 'Escape', keys: '{Escape}' },
])('closes only the note on $name in the message field', async ({ keys }) => {
  await render()
  await pressVibe()
  act(() => {
    requireElement('textarea').focus()
  })
  await choose(scratch)
  const shown = view()
  await press(keys)
  const outcome = () => ({ shown, after: view(), closed })

  await vi.waitFor(() => {
    expect(outcome()).toEqual({
      shown: { ...off, note: turnedOffNote },
      after: off,
      closed: 0,
    })
  })
})
