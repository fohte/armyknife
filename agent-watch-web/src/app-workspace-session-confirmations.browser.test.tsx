import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { AppWorkspaceSessionConfirmations } from '#app-workspace-session-confirmations'
import type { BackgroundTask, Session } from '#types'

const idleSession: Session = {
  id: 'sample-session',
  category: 'needs_action',
  activityStatus: 'waiting',
  isPaused: false,
  kind: 'Question',
  title: 'Sample question',
  preview: null,
  elapsedSeconds: 0,
  unread: false,
  task: null,
  repo: 'sample/repository',
  project: 'sample project',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}

const session: Session = {
  ...idleSession,
  runningTaskCounts: { backgroundTasks: 1, subagents: 1 },
}

const stoppedSession: Session = {
  ...session,
  category: 'waiting',
  kind: null,
  activityStatus: 'stopped',
  waitingForBackgroundTasks: true,
}

const benchmark: BackgroundTask = {
  id: 'sample-benchmark',
  description: 'Run the sample benchmark',
  elapsedSeconds: 250,
  kind: 'background_task',
}

const questionBody =
  'It is waiting for your answer to a question. Closing ends the session, and the question stays unanswered.'
const shortcuts = '↵ Close session · Esc Cancel'
const oneMore = 'This is still running too. Closing also stops it.'
const severalMore = 'These are still running too. Closing also stops them.'
const stillWorking =
  'It is still working too. Closing also stops the work in progress.'
const laterBody =
  'You set it aside for later. Closing ends the session, and it leaves Later.'
const oneListed = ['Background tasks (1)', 'Run the sample benchmark4m 10s']
const counted = ['Background tasks (1)', '', 'Subagents (1)', '']

let container: HTMLDivElement
let root: Root | null = null
let requests: { url: string; respond: (response: Response) => void }[] = []

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  // Keeps the elapsed times of the listed tasks still.
  vi.spyOn(Date, 'now').mockReturnValue(0)
  vi.stubGlobal(
    'fetch',
    (url: string) =>
      new Promise<Response>((respond) => {
        requests.push({ url, respond })
      }),
  )
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  requests = []
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

function open(closing: Session) {
  act(() => {
    root?.render(
      <AppWorkspaceSessionConfirmations
        isMobile={false}
        closeConfirmationSession={closing}
        closeConfirmationChildren={[]}
        discardConfirmation={undefined}
        onCancelClose={() => undefined}
        onConfirmClose={() => undefined}
        onCancelDiscard={() => undefined}
        onConfirmDiscard={() => undefined}
      />,
    )
  })
}

function texts(selector: string) {
  return [...document.querySelectorAll(selector)].map(
    (element) => element.textContent,
  )
}

function dialog() {
  return {
    paragraphs: texts('.session-close-confirmation > p'),
    running: texts(
      '.session-close-confirmation-running-heading, .session-close-confirmation-running li, .session-close-confirmation-running [role="alert"] > span',
    ),
  }
}

function requestedUrls() {
  return requests.map(({ url }) => url)
}

async function respond(response: Response, requestIndex = -1) {
  const request = requests.at(requestIndex)
  await act(async () => {
    request?.respond(response)
    await new Promise((resolve) => setTimeout(resolve, 50))
  })
}

function conversation(backgroundTasks: readonly BackgroundTask[]) {
  return Response.json({
    messages: [],
    backgroundTasks,
    hasUnansweredProposal: false,
    activeQuestionIndex: null,
    start: 0,
    total: 0,
  })
}

it.each([
  {
    name: 'nothing is running',
    closing: idleSession,
    paragraphs: [questionBody, shortcuts],
  },
  {
    name: 'there is no terminal pane',
    closing: { ...session, canOpenInTerminal: false },
    paragraphs: [questionBody, shortcuts],
  },
])(
  'keeps the plain confirmation and reads nothing when $name',
  ({ closing, paragraphs }) => {
    open(closing)

    const snapshot = () => ({ ...dialog(), urls: requestedUrls() })
    expect(snapshot()).toEqual({
      paragraphs,
      running: [],
      urls: [],
    })
  },
)

it('reads a working session that reports no counts', async () => {
  open({ ...idleSession, activityStatus: 'working' })
  const loading = dialog()
  await respond(conversation([benchmark]))

  const snapshot = () => ({ loading, loaded: dialog(), urls: requestedUrls() })
  expect(snapshot()).toEqual({
    loading: {
      paragraphs: [questionBody, stillWorking, shortcuts],
      running: [],
    },
    loaded: {
      paragraphs: [questionBody, stillWorking, oneMore, shortcuts],
      running: oneListed,
    },
    urls: ['/api/sessions/sample-session/messages?limit=100'],
  })
})

it('shows counted rows, then a retry after a failure, then the read list', async () => {
  open(session)
  const loading = dialog()
  await respond(new Response('', { status: 500 }))
  const failed = dialog()
  act(() => {
    document
      .querySelector<HTMLButtonElement>(
        '.session-close-confirmation-running button',
      )
      ?.click()
  })
  const retrying = dialog()
  const focused = document.activeElement?.textContent
  await respond(conversation([benchmark]))

  const pending = {
    paragraphs: [questionBody, severalMore, shortcuts],
    running: counted,
  }
  const snapshot = () => ({
    loading,
    failed,
    retrying,
    focused,
    loaded: dialog(),
  })
  expect(snapshot()).toEqual({
    focused: 'Cancel',
    loading: pending,
    failed: {
      paragraphs: [questionBody, severalMore, shortcuts],
      running: ['Could not load what is still running.'],
    },
    retrying: pending,
    loaded: {
      paragraphs: [questionBody, oneMore, shortcuts],
      running: oneListed,
    },
  })
})

it('keeps the list while reading it again, and drops it once nothing runs', async () => {
  open(session)
  await respond(conversation([benchmark]))
  open({
    ...session,
    runningTaskCounts: { backgroundTasks: 2, subagents: 0 },
  })
  const rereading = dialog()
  const readCount = requests.length
  open(idleSession)

  const snapshot = () => ({ rereading, readCount, settled: dialog() })
  expect(snapshot()).toEqual({
    rereading: {
      paragraphs: [questionBody, oneMore, shortcuts],
      running: oneListed,
    },
    readCount: 2,
    settled: { paragraphs: [questionBody, shortcuts], running: [] },
  })
})

it('ignores a read that answers after a newer one', async () => {
  open(session)
  open({
    ...session,
    runningTaskCounts: { backgroundTasks: 2, subagents: 0 },
  })
  await respond(conversation([benchmark]))
  await respond(conversation([]), 0)

  expect(dialog()).toEqual({
    paragraphs: [questionBody, oneMore, shortcuts],
    running: oneListed,
  })
})

it('does not bring back a dropped list while reading the next one', async () => {
  open(session)
  await respond(conversation([benchmark]))
  open(idleSession)
  open(session)

  expect(dialog()).toEqual({
    paragraphs: [questionBody, severalMore, shortcuts],
    running: counted,
  })
})

it.each([
  {
    name: 'drops the added sentence and list',
    closing: session,
    expected: { paragraphs: [questionBody, shortcuts], running: [] },
  },
  {
    name: 'keeps the counted copy and headings of a stopped session',
    closing: stoppedSession,
    expected: {
      paragraphs: [
        'These are still running. Closing stops them and ends the session.',
        '↵ Stop and close · Esc Cancel',
      ],
      running: ['Background tasks (1)', 'Subagents (1)'],
    },
  },
])('$name when the read list is empty', async ({ closing, expected }) => {
  open(closing)
  await respond(conversation([]))

  expect(dialog()).toEqual(expected)
})

it.each([
  {
    name: 'a session that needs action while working',
    closing: { ...idleSession, activityStatus: 'working' as const },
    paragraphs: [questionBody, stillWorking, shortcuts],
  },
  {
    name: 'a Later session while working',
    closing: {
      ...idleSession,
      category: 'later' as const,
      activityStatus: 'working' as const,
    },
    paragraphs: [laterBody, stillWorking, shortcuts],
  },
  {
    name: 'a working session with tasks left',
    closing: { ...session, activityStatus: 'working' as const },
    paragraphs: [questionBody, stillWorking, severalMore, shortcuts],
  },
  {
    name: 'a session in progress',
    closing: {
      ...idleSession,
      category: 'in_progress' as const,
      kind: null,
      activityStatus: 'working' as const,
    },
    paragraphs: [
      'It is working now. Closing stops the work in progress and ends the session.',
      '↵ Stop and close · Esc Cancel',
    ],
  },
  {
    name: 'a stopped session',
    closing: { ...idleSession, activityStatus: 'stopped' as const },
    paragraphs: [questionBody, shortcuts],
  },
  {
    name: 'a working session without a terminal pane',
    closing: {
      ...idleSession,
      activityStatus: 'working' as const,
      canOpenInTerminal: false,
    },
    paragraphs: [questionBody, shortcuts],
  },
])(
  'adds the running turn sentence only where closing stops it unsaid: $name',
  ({ closing, paragraphs }) => {
    open(closing)

    expect(dialog().paragraphs).toEqual(paragraphs)
  },
)

it('shows the session line under the title when the running turn is added', () => {
  open({ ...idleSession, activityStatus: 'working' })

  const fromTop = [
    ...document.querySelectorAll(
      '.session-close-confirmation > :is(h2, p, .session-close-confirmation-session)',
    ),
  ]
    .sort(
      (a, b) => a.getBoundingClientRect().top - b.getBoundingClientRect().top,
    )
    .map((element) => element.textContent)

  expect(fromTop).toEqual([
    'Close without answering?',
    'QuestionSample question',
    questionBody,
    stillWorking,
    shortcuts,
  ])
})
