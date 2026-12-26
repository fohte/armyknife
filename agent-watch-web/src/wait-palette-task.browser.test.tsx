import { useRef, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import {
  afterEach,
  beforeEach,
  describe,
  expect,
  it,
  onTestFinished,
  vi,
} from 'vitest'
import { page, userEvent } from 'vitest/browser'

import { AppWorkspaceLaterOverlays } from '#app-workspace-later-overlays'
import { AsyncActionFeedbackProvider } from '#async-action-feedback'
import type { SavedWait } from '#components/wait-condition-text'
import type { Session } from '#types'
import { useSessionTaskSetup } from '#use-session-task-setup'
import { useWaitPalette } from '#use-wait-palette'

const pullRequestUrl = 'https://github.com/sample-org/paper-boat/pull/821'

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
  task: null,
  repo: 'sample-org/paper-boat',
  project: 'paper-boat',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}
const otherSession: Session = {
  ...session,
  id: 'session-imaginary-other',
  title: 'Review an imagined setup',
  task: {
    id: 'task-imaginary-launch',
    number: 52,
    title: 'Prepare a fictional launch',
    priority: null,
  },
}
const sessions = [session, otherSession]
const recentSessionIds: string[] = []

const plantTask = {
  id: 'task-imaginary-plants',
  number: 64,
  title: 'Water the fictional plants',
  priority: 2,
  project: 'paper-boat',
  updatedAt: null,
}
const kiteTask = {
  id: 'task-imaginary-kite',
  number: 65,
  title: 'Fly the fictional kite',
  updatedAt: null,
}

const onSubmit = vi.fn<(targets: readonly string[], saved: SavedWait) => void>()
const noop = () => undefined

function Harness({ isMobile }: { isMobile: boolean }) {
  const [openSessionId, setOpenSessionId] = useState<string | null>(session.id)
  const taskSetups = useSessionTaskSetup({
    openSessionId,
    onChooseWait: setOpenSessionId,
  })
  const waitPalette = useWaitPalette({
    sessionId: openSessionId,
    sessions,
    recentSessionIds,
    taskSetups,
  })
  const mainFocusRef = useRef<HTMLElement>(null)
  const laterSubmissionInFlight = useRef(false)
  if (openSessionId === null) {
    return (
      <>
        <button
          className="reopen"
          type="button"
          onClick={() => {
            setOpenSessionId(session.id)
          }}
        >
          Reopen
        </button>
        <button
          className="open-other"
          type="button"
          onClick={() => {
            setOpenSessionId(otherSession.id)
          }}
        >
          Open the other session
        </button>
      </>
    )
  }
  return (
    <AppWorkspaceLaterOverlays
      isMobile={isMobile}
      laterMutationPending={false}
      laterSession={sessions.find(({ id }) => id === openSessionId)}
      laterSubmissionInFlight={laterSubmissionInFlight}
      laterTimes={null}
      laterTimesError={false}
      mainFocusRef={mainFocusRef}
      onBackNow={noop}
      onCancel={noop}
      onCloseWaitPalette={() => {
        setOpenSessionId(null)
      }}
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
let posted: unknown[]
let answers: ((status: number, body: object) => void)[]
let listTasks: (url: string) => Promise<Response>
let related: object[]

const json = (body: object, status = 200) =>
  new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  })

const texts = (selector: string) =>
  Array.from(document.querySelectorAll(selector), (element) =>
    element.textContent.trim(),
  )

function find(selector: string) {
  const element = document.querySelector<HTMLElement>(selector)
  if (element === null) throw new Error(`${selector} was not rendered`)
  return element
}

function button(text: string) {
  const element = Array.from(document.querySelectorAll('button')).find(
    (candidate) => candidate.textContent === text,
  )
  if (element === undefined) throw new Error(`${text} was not rendered`)
  return element
}

function focused() {
  const active = document.activeElement
  return active?.getAttribute('role') === 'combobox'
    ? active.getAttribute('aria-label')
    : active?.textContent
}

function noTaskScreen() {
  return {
    failure: texts('.wait-palette-task-failure > span'),
    buttons: texts('.wait-palette-task-actions button'),
    note: texts('.wait-palette-task-note'),
    focused: focused(),
  }
}

function chooseScreen() {
  const wait = document.querySelector<HTMLButtonElement>('.wait-palette-wait')
  return {
    pending: texts('.wait-palette-pending'),
    saved: texts('.wait-palette-summary > p:nth-of-type(2)'),
    wait:
      wait === null
        ? null
        : { label: wait.textContent, disabled: wait.disabled },
  }
}

function listScreen() {
  return {
    chip: texts('.wait-palette-entry-chip'),
    rows: texts('.wait-palette-row-copy'),
    messages: texts('.wait-palette-task-message > *'),
    footer: texts('.wait-palette-footer span'),
    focused: focused(),
  }
}

function toasts() {
  return Array.from(
    document.querySelectorAll('.async-action-toast-stack .async-action-item'),
    (item) => ({
      title: item.querySelector('strong')?.textContent,
      reason: item.querySelector('.async-action-note--body')?.textContent,
      buttons: Array.from(
        item.querySelectorAll('button:not(.async-action-dismiss)'),
        (element) => element.textContent,
      ),
    }),
  )
}

async function answer(status: number, body: object) {
  await vi.waitFor(() => {
    if (answers.length === 0) throw new Error('No request is waiting')
  })
  answers.shift()?.(status, body)
}

const created = { taskId: 'task-imaginary-new', taskNumber: 73 }
const linkFailure = {
  error: 'tq did not answer',
  code: 'task_link_failed',
  ...created,
}
const row = () => `[data-candidate-id="pull_request:${pullRequestUrl}"]`

async function pickPullRequest() {
  await vi.waitFor(() => {
    find(row())
  })
  await userEvent.click(find(row()))
}

async function waitForText(selector: string, text: string) {
  await vi.waitFor(() => {
    if (!texts(selector).includes(text)) {
      throw new Error(`${text} was not rendered`)
    }
  })
}

function render(isMobile = false) {
  root.render(
    <AsyncActionFeedbackProvider>
      <Harness isMobile={isMobile} />
    </AsyncActionFeedbackProvider>,
  )
  return vi.waitFor(() => {
    find('.wait-palette-no-task')
  })
}

async function openList() {
  await userEvent.click(button('Link an existing task…'))
}

beforeEach(() => {
  onSubmit.mockClear()
  posted = []
  answers = []
  listTasks = () => Promise.resolve(json({ tasks: [plantTask, kiteTask] }))
  related = [
    {
      kind: 'pull_request',
      reference: pullRequestUrl,
      title: 'Publish an imaginary update',
      state: 'open',
      isResolved: false,
    },
  ]
  vi.stubGlobal('fetch', (url: string, init?: RequestInit) => {
    if (url.endsWith('/task')) {
      const body = init?.body
      posted.push(typeof body === 'string' ? JSON.parse(body) : body)
      return new Promise<Response>((resolve) => {
        answers.push((status, body) => {
          resolve(json(body, status))
        })
      })
    }
    if (url.startsWith('/api/tq-tasks')) return listTasks(url)
    return Promise.resolve(json({ related, search: [] }))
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

it('creates a tq task from ⌘K and then saves what to wait for on it', async () => {
  await render()
  const before = noTaskScreen()
  await userEvent.click(button('Create a tq task for it'))
  await pickPullRequest()
  await userEvent.keyboard('{Meta>}{Enter}{/Meta}')
  const pending = chooseScreen()
  const submittedWhilePending = onSubmit.mock.calls.length
  await answer(200, created)
  await waitForText(
    '.wait-palette-summary > p',
    'Saved on tq-73, so its session goes to Later.',
  )
  const done = chooseScreen()
  await userEvent.click(find('.wait-palette-wait'))

  const snapshot = () => ({
    before,
    pending,
    submittedWhilePending,
    done,
    posted,
    submitted: onSubmit.mock.calls,
    toasts: toasts(),
  })
  expect(snapshot()).toEqual({
    before: {
      failure: [],
      buttons: ['Create a tq task for it', 'Link an existing task…'],
      note: [
        'The new task is titled Prepare an imaginary announcement in sample-org/paper-boat. Then you pick what to wait for.',
      ],
      focused: 'Create a tq task for it',
    },
    pending: {
      pending: ['Creating the tq task for this session…'],
      saved: [
        'Will be saved on the new tq task, so only this session goes to Later.',
      ],
      wait: { label: 'Wait for 1⌘↵', disabled: true },
    },
    submittedWhilePending: 0,
    done: {
      pending: [],
      saved: ['Saved on tq-73, so its session goes to Later.'],
      wait: { label: 'Wait for 1⌘↵', disabled: false },
    },
    posted: [{ type: 'create', title: 'Prepare an imaginary announcement' }],
    submitted: [
      [
        [pullRequestUrl],
        {
          conditions: 'PR #821 is merged',
          sessions: 'tq-73 · 1 session',
        },
      ],
    ],
    toasts: [],
  })
})

it('links a task picked from the list with the keyboard', async () => {
  await render()
  await openList()
  await waitForText('.wait-palette-row-detail', 'tq task')
  const list = listScreen()
  await userEvent.keyboard('{Escape}')
  const back = noTaskScreen().focused
  await openList()
  await waitForText('.wait-palette-row-detail', 'tq task')
  await userEvent.keyboard('{ArrowDown}')
  find('input[role="combobox"]').dispatchEvent(
    new KeyboardEvent('keydown', {
      key: 'Enter',
      isComposing: true,
      bubbles: true,
    }),
  )
  const postedWhileComposing = posted.length
  await userEvent.keyboard('{Enter}')
  await pickPullRequest()
  const pending = chooseScreen()
  await answer(200, { ok: true })
  await waitForText(
    '.wait-palette-summary > p',
    'Saved on tq-65, so its session goes to Later.',
  )

  const snapshot = () => ({
    list,
    back,
    postedWhileComposing,
    pending,
    done: chooseScreen(),
    posted,
  })
  expect(snapshot()).toEqual({
    list: {
      chip: ['› Link a tq task…'],
      rows: [
        'tq-64Water the fictional plantstq task · P2 · paper-boat',
        'tq-65Fly the fictional kitetq task',
      ],
      messages: [],
      footer: ['↑↓ Move', '↵ Link', 'Esc Back'],
      focused: 'Search tq tasks',
    },
    back: 'Link an existing task…',
    postedWhileComposing: 0,
    pending: {
      pending: ['Linking tq-65 to this session…'],
      saved: ['Will be saved on tq-65, so all of its sessions go to Later.'],
      wait: { label: 'Wait for 1⌘↵', disabled: true },
    },
    done: {
      pending: [],
      saved: ['Saved on tq-65, so its session goes to Later.'],
      wait: { label: 'Wait for 1⌘↵', disabled: false },
    },
    posted: [{ type: 'link', taskId: 'task-imaginary-kite' }],
  })
})

it('links the created task after linking it failed, keeping the picks', async () => {
  await render()
  await userEvent.click(button('Create a tq task for it'))
  await pickPullRequest()
  await answer(502, linkFailure)
  await waitForText('.wait-palette-task-actions button', 'Link tq-73')
  const failed = noTaskScreen()
  await openList()
  await waitForText('.wait-palette-row-detail', 'tq task')
  await userEvent.keyboard('{Enter}')
  await answer(500, { error: 'tq is busy' })
  await waitForText('.wait-palette-task-failure > span', 'tq is busy')
  const linkedOtherFailed = noTaskScreen()
  await userEvent.click(button('Link tq-73'))
  await answer(200, { ok: true })
  await waitForText(
    '.wait-palette-summary > p',
    'Saved on tq-73, so its session goes to Later.',
  )

  const snapshot = () => ({
    failed,
    linkedOtherFailed,
    done: chooseScreen(),
    posted,
  })
  const note = [
    'Links the task that was already created. Then you pick what to wait for.',
  ]
  const buttons = ['Link tq-73', 'Link an existing task…']
  expect(snapshot()).toEqual({
    failed: {
      failure: [
        'Created tq-73, but could not link it to this session',
        'tq did not answer',
      ],
      buttons,
      note,
      focused: 'Link tq-73',
    },
    linkedOtherFailed: {
      failure: ['Could not link tq-64', 'tq is busy'],
      buttons,
      note,
      focused: 'Link an existing task…',
    },
    done: {
      pending: [],
      saved: ['Saved on tq-73, so its session goes to Later.'],
      wait: { label: 'Wait for 1⌘↵', disabled: false },
    },
    posted: [
      { type: 'create', title: 'Prepare an imaginary announcement' },
      { type: 'link', taskId: 'task-imaginary-plants' },
      { type: 'link', taskId: 'task-imaginary-new' },
    ],
  })
})

it('toasts a creation only while ⌘K is closed and opens the pick screen from it', async () => {
  await render()
  await userEvent.click(button('Create a tq task for it'))
  const whileOpen = toasts()
  await userEvent.keyboard('{Escape}')
  await waitForText('.async-action-item strong', 'Creating the tq task')
  const closed = toasts()
  await userEvent.click(find('.reopen'))
  await vi.waitFor(() => {
    if (toasts().length > 0) throw new Error('The toast is still shown')
  })
  const reopened = chooseScreen().pending
  await userEvent.keyboard('{Escape}')
  await answer(200, created)
  await waitForText('.async-action-item strong', 'Created tq-73')
  const finished = toasts()
  await userEvent.click(button('Choose what to wait for'))
  await vi.waitFor(() => {
    find('.wait-palette-wait')
  })

  const snapshot = () => ({
    whileOpen,
    closed,
    reopened,
    finished,
    opened: toasts(),
  })
  expect(snapshot()).toEqual({
    whileOpen: [],
    closed: [{ title: 'Creating the tq task', reason: undefined, buttons: [] }],
    reopened: ['Creating the tq task for this session…'],
    finished: [
      {
        title: 'Created tq-73',
        reason: undefined,
        buttons: ['Choose what to wait for'],
      },
    ],
    opened: [],
  })
})

describe('after a failure while ⌘K is closed', () => {
  async function failWhileClosed() {
    await render()
    await userEvent.click(button('Create a tq task for it'))
    await userEvent.keyboard('{Escape}')
    await answer(502, linkFailure)
    await waitForText('.async-action-item button', 'Retry')
  }

  it('only links the created task on Retry', async () => {
    await failWhileClosed()
    const failed = toasts()
    await userEvent.click(button('Retry'))
    await answer(200, { ok: true })
    await waitForText('.async-action-item strong', 'Linked tq-73')

    const snapshot = () => ({ failed, posted })
    expect(snapshot()).toEqual({
      failed: [
        {
          title: 'Created tq-73, but could not link it to this session',
          reason: 'tq did not answer',
          buttons: ['Retry', 'Details'],
        },
      ],
      posted: [
        { type: 'create', title: 'Prepare an imaginary announcement' },
        { type: 'link', taskId: 'task-imaginary-new' },
      ],
    })
  })

  it('shows the failure in ⌘K again in place of the toast', async () => {
    await failWhileClosed()
    await userEvent.click(find('.reopen'))
    await vi.waitFor(() => {
      if (toasts().length > 0) throw new Error('The toast is still shown')
    })

    expect(noTaskScreen().failure).toEqual([
      'Created tq-73, but could not link it to this session',
      'tq did not answer',
    ])
  })
})

it.each([
  {
    name: 'offers to create a task when none is open',
    respond: () => json({ tasks: [] }),
    messages: ['No open tq tasks.', 'Create a tq task for it'],
  },
  {
    name: 'offers to retry when the tasks cannot be loaded',
    respond: () => json({ error: 'tq is busy' }, 502),
    messages: ['Could not load tq tasks.', 'Retry'],
  },
])('$name', async ({ respond, messages }) => {
  listTasks = () => Promise.resolve(respond())
  await render()
  await openList()
  await waitForText('.wait-palette-task-message > p', messages[0] ?? '')

  expect(listScreen().messages).toEqual(messages)
})

it('keeps the results of the latest search when an older one arrives late', async () => {
  const pending = new Map<string, (response: Response) => void>()
  listTasks = (url) =>
    new Promise((resolve) => {
      pending.set(url, resolve)
    })
  const requested = async (url: string) => {
    await vi.waitFor(() => {
      if (!pending.has(url)) throw new Error(`${url} was not requested`)
    })
    return (tasks: object[]) => pending.get(url)?.(json({ tasks }))
  }
  await render()
  await openList()
  await userEvent.keyboard('a')
  const answerOlder = await requested('/api/tq-tasks?q=a')
  await userEvent.keyboard('b')
  const answerLatest = await requested('/api/tq-tasks?q=ab')
  answerLatest([])
  await waitForText('.wait-palette-task-message > p', 'No tq tasks found.')
  answerOlder([kiteTask])
  await new Promise((resolve) => setTimeout(resolve, 50))

  expect(listScreen()).toEqual({
    chip: ['› Link a tq task…'],
    rows: [],
    messages: ['No tq tasks found.'],
    footer: ['↑↓ Move', '↵ Link', 'Esc Back'],
    focused: 'Search tq tasks',
  })
})

it('goes back from the list with the button on a phone', async () => {
  const { innerWidth, innerHeight } = window
  onTestFinished(() => page.viewport(innerWidth, innerHeight))
  await page.viewport(390, 844)
  await render(true)
  await openList()
  await waitForText('.wait-palette-row-detail', 'tq task')
  const keys = texts('.wait-palette-row kbd')
  await userEvent.click(find('[aria-label="Back"]'))

  const snapshot = () => ({ keys, focused: noTaskScreen().focused })
  expect(snapshot()).toEqual({
    keys: [],
    focused: 'Link an existing task…',
  })
})

it('does not press a button with the Enter still held from the menu', async () => {
  await render()
  const event = new KeyboardEvent('keydown', {
    key: 'Enter',
    repeat: true,
    bubbles: true,
    cancelable: true,
  })
  button('Create a tq task for it').dispatchEvent(event)

  const snapshot = () => ({ prevented: event.defaultPrevented, posted })
  expect(snapshot()).toEqual({
    prevented: true,
    posted: [],
  })
})

it('drops the linked task from what can be waited for', async () => {
  related.push(
    ...[plantTask, kiteTask].map(({ id, number, title }) => ({
      kind: 'task',
      reference: id,
      number,
      title,
      state: 'open',
      isResolved: false,
    })),
  )
  const candidates = () =>
    Array.from(document.querySelectorAll('[data-candidate-id]'), (element) =>
      element.getAttribute('data-candidate-id'),
    )
  await render()
  await openList()
  await waitForText('.wait-palette-row-detail', 'tq task')
  await userEvent.keyboard('{Enter}')
  await vi.waitFor(() => {
    find(row())
  })
  const pending = candidates()
  await answer(200, { ok: true })
  await vi.waitFor(() => {
    if (texts('.wait-palette-pending').length > 0) {
      throw new Error('The task is still being linked')
    }
  })
  await vi.waitFor(() => {
    find(row())
  })

  const rest = [
    `pull_request:${pullRequestUrl}`,
    'task:task-imaginary-kite',
  ].sort()
  const snapshot = () => ({
    pending: pending.sort(),
    linked: candidates().sort(),
  })
  expect(snapshot()).toEqual({ pending: rest, linked: rest })
})

it('does not carry picks over when a toast switches to another session', async () => {
  await render()
  await userEvent.click(button('Create a tq task for it'))
  await userEvent.keyboard('{Escape}')
  await userEvent.click(find('.open-other'))
  await pickPullRequest()
  const other = chooseScreen().wait
  await answer(200, created)
  await waitForText('.async-action-item strong', 'Created tq-73')
  // The toast may lie under the overlay, where a pointer cannot reach it.
  button('Choose what to wait for').click()
  await waitForText('.wait-palette-session-chip', session.title)

  const snapshot = () => ({ other, switched: chooseScreen() })
  expect(snapshot()).toEqual({
    other: { label: 'Wait for 1⌘↵', disabled: false },
    switched: {
      pending: [],
      saved: [],
      wait: { label: 'Wait⌘↵', disabled: true },
    },
  })
})
