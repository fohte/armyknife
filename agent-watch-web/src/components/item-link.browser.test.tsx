import '#index.css'

import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { ConversationMessageRow } from '#components/conversation-message-row'
import {
  MarkdownMessage,
  MarkdownSessionLinksProvider,
} from '#components/markdown-message'
import { ReferencesAsWritten } from '#components/markdown-reference-links'
import {
  fewSessions,
  relatedSession,
} from '#components/task-sessions-fixtures.test'
import {
  createReferencedItemStores,
  type ReferencedGithubItem,
  ReferencedItemsContext,
  type ReferencedTask,
} from '#referenced-items'
import {
  createReferencedSessionStore,
  ReferencedSessionsContext,
} from '#referenced-sessions'
import type { ChatItem, Session, SessionLinkTarget } from '#types'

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
  taskSessions?: (Response | Promise<Response>)[]
  github?: Response[]
  taskIds?: Response[]
}) {
  const fetcher = vi.fn<typeof fetch>((_, init) => {
    const body = typeof init?.body === 'string' ? init.body : ''
    const kind = body.startsWith('{"taskSessions"')
      ? 'taskSessions'
      : body.startsWith('{"taskIds"')
        ? 'taskIds'
        : body.startsWith('{"tasks"')
          ? 'tasks'
          : 'github'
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

async function renderMessage(
  markdown: string,
  {
    isMobile = false,
    sessions = [],
    asWritten = false,
    app,
  }: {
    isMobile?: boolean
    sessions?: SessionLinkTarget[]
    asWritten?: boolean
    // What the app and the view around a message do with clicks.
    app?: {
      openReferenced: (id: string) => void
      onSelectSession: (id: string) => void
      onClickAround: () => void
    }
  } = {},
) {
  const items = createReferencedItemStores()
  act(() => {
    root.render(
      <ReferencedSessionsContext.Provider
        value={
          app === undefined
            ? null
            : {
                store: createReferencedSessionStore(),
                open: app.openReferenced,
              }
        }
      >
        <ReferencedItemsContext.Provider value={items}>
          <MarkdownSessionLinksProvider
            sessions={sessions}
            isMobile={isMobile}
            {...(app === undefined
              ? {}
              : { onSelectSession: app.onSelectSession })}
          >
            <ReferencesAsWritten.Provider value={asWritten}>
              <div onClick={app?.onClickAround}>
                <MarkdownMessage>{markdown}</MarkdownMessage>
              </div>
            </ReferencesAsWritten.Provider>
          </MarkdownSessionLinksProvider>
        </ReferencedItemsContext.Provider>
      </ReferencedSessionsContext.Provider>,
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

it('gives only the first mention in a message its title', async () => {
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
    link(taskUrl, 'tq-2048', 'To do'),
  ])
})

it('shows a task URL with a UUID as the bare reference, asking again after a failure', async () => {
  const taskId = '0198c0de-0000-7000-8000-00000000000a'
  const taskIdUrl = `https://tq.fohte.net/tasks/${taskId}`
  stubReferences({
    taskIds: [
      new Response(null, { status: 500 }),
      answer({
        taskIds: { found: [{ id: taskId, number: 2048 }], failed: [] },
      }),
    ],
    tasks: [answer({ tasks: { found: [task], failed: [] } })],
  })
  const items = createReferencedItemStores()
  // A new key shows the message again.
  const show = async (key: string) => {
    act(() => {
      root.render(
        <ReferencedItemsContext.Provider value={items}>
          <MarkdownSessionLinksProvider sessions={[]}>
            <MarkdownMessage key={key}>{taskIdUrl}</MarkdownMessage>
          </MarkdownSessionLinksProvider>
        </ReferencedItemsContext.Provider>,
      )
    })
    await settle()
  }

  await show('first')
  const before = links()
  await show('again')

  const getActual = () => ({ before, after: links() })
  expect(getActual()).toEqual({
    before: [
      { href: taskIdUrl, text: taskIdUrl, state: null, target: '_blank' },
    ],
    after: [
      {
        href: taskUrl,
        text: `tq-2048${task.title}`,
        state: 'To do',
        target: '_blank',
      },
    ],
  })
})

const reference = 'sample-org/example-service#2061'
const writtenPullUrl = 'https://github.com/sample-org/example-service/pull/2061'

const codeTexts = () =>
  Array.from(container.querySelectorAll('code'), (code) => code.textContent)

function stubPullRequest() {
  return stubReferences({
    github: [answer({ github: { found: [pullRequest], failed: [] } })],
  })
}

it('shows a link and inline code as the bare reference, with one title', async () => {
  stubPullRequest()

  await renderMessage(
    `[PR #2061](${writtenPullUrl}), \`${reference}\`, ${reference}`,
  )

  const getActual = () => ({
    text: container.textContent,
    links: links(),
    code: codeTexts(),
  })
  const link = (text: string) => ({
    href: pullRequestUrl,
    text,
    state: 'Open',
    target: '_blank',
  })
  expect(getActual()).toEqual({
    text: `${reference}${pullRequest.title}, ${reference}, ${reference}`,
    links: [
      link(`${reference}${pullRequest.title}`),
      link(reference),
      link(reference),
    ],
    code: [],
  })
})

it.each([
  {
    name: 'an emphasized number',
    markdown: `[**#2061**](${writtenPullUrl})`,
    text: `${reference}${pullRequest.title}`,
  },
  {
    name: 'a bare URL that Japanese text follows',
    markdown: `${writtenPullUrl}を確認`,
    text: `${reference}${pullRequest.title}を確認`,
  },
  {
    name: 'a link with other words',
    markdown: `[通知の修正](${writtenPullUrl})`,
    text: `通知の修正 ${reference}${pullRequest.title}`,
  },
])('looks up a reference from $name', async ({ markdown, text }) => {
  const fetcher = stubPullRequest()

  await renderMessage(markdown)

  const getActual = () => ({
    text: container.textContent,
    links: links(),
    requests: fetcher.mock.calls.map(([, init]) => init?.body),
  })
  expect(getActual()).toEqual({
    text,
    links: [
      {
        href: pullRequestUrl,
        text: `${reference}${pullRequest.title}`,
        state: 'Open',
        target: '_blank',
      },
    ],
    requests: [JSON.stringify({ github: [reference], wait: true })],
  })
})

it('leaves links and inline code to what does not exist as written', async () => {
  stubReferences({
    tasks: [answer({ tasks: { found: [], failed: [] } })],
    github: [answer({ github: { found: [pullRequest], failed: [] } })],
  })
  const missingUrl = 'https://github.com/sample-org/example-service/pull/9999'
  const missing = 'sample-org/example-service#9999'
  const commentUrl = `${writtenPullUrl}#issuecomment-1`

  await renderMessage(
    `[#9999](${missingUrl}) \`${missing}\` \`tq-9999\` [#2061](${commentUrl})`,
  )

  const link = (href: string, text: string) => ({
    href,
    text,
    state: null,
    target: '_blank',
  })
  const getActual = () => ({ links: links(), code: codeTexts() })
  expect(getActual()).toEqual({
    links: [link(missingUrl, '#9999'), link(commentUrl, '#2061')],
    code: [missing, 'tq-9999'],
  })
})

it.each([
  {
    place: 'a conversation',
    asWritten: false,
    text: `tq-2048 の修正 ${reference}${pullRequest.title}`,
    link: { text: `${reference}${pullRequest.title}`, state: 'Open' },
  },
  {
    place: 'a document',
    asWritten: true,
    text: 'tq-2048 の修正',
    link: { text: 'tq-2048 の修正', state: null },
  },
])(
  'gives the code in a link label no link of its own in $place',
  async ({ asWritten, text, link }) => {
    stubReferences({
      tasks: [answer({ tasks: { found: [task], failed: [] } })],
      github: [answer({ github: { found: [pullRequest], failed: [] } })],
    })

    await renderMessage(`[\`tq-2048\` の修正](${writtenPullUrl})`, {
      asWritten,
    })

    const getActual = () => ({
      text: container.textContent,
      links: links(),
      code: codeTexts(),
    })
    expect(getActual()).toEqual({
      text,
      links: [{ href: pullRequestUrl, target: '_blank', ...link }],
      code: ['tq-2048'],
    })
  },
)

it('keeps the characters of a link and inline code in a document', async () => {
  stubPullRequest()

  await renderMessage(`[通知の修正](${writtenPullUrl}) と \`${reference}\``, {
    asWritten: true,
  })

  const link = (text: string) => ({
    href: pullRequestUrl,
    text,
    state: null,
    target: '_blank',
  })
  const getActual = () => ({
    text: container.textContent,
    links: links(),
    code: codeTexts(),
  })
  expect(getActual()).toEqual({
    text: `通知の修正 と ${reference}`,
    links: [link('通知の修正'), link(reference)],
    code: [reference],
  })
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

it('shows a link and inline code with a failed lookup as gray links', async () => {
  stubReferences({
    github: [answer({ github: { found: [], failed: [reference] } })],
  })

  await renderMessage(`[#2061](${writtenPullUrl}) \`${reference}\``)

  const link = {
    href: pullRequestUrl,
    text: reference,
    state: 'GitHub',
    target: '_blank',
  }
  const getActual = () => ({
    text: container.textContent,
    links: links(),
    code: codeTexts(),
  })
  expect(getActual()).toEqual({
    text: `${reference} ${reference}`,
    links: [link, link],
    code: [],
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

it('names a proposal without a session ID after the session that wrote it', async () => {
  const senderId = '11111111-1111-4111-8111-111111111111'
  const childId = '22222222-2222-4222-8222-222222222222'
  const title = 'Choose a retry limit'
  const found = [
    'sample-session/proposal-4',
    `${senderId}/proposal-4`,
    `${childId}/proposal-1`,
  ].map((reference) => ({ reference, title, state: 'waiting' }))
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>(() =>
      Promise.resolve(answer({ cards: { found, failed: [] } })),
    ),
  )
  const messages: ChatItem[] = [
    { type: 'user', text: `proposal-4 ${title} chose In the config file` },
    {
      type: 'peer',
      direction: 'from',
      session_id: senderId,
      content: [{ type: 'text', text: 'See proposal-4.' }],
    },
    {
      type: 'todo',
      seq: 2,
      title: 'Check the sample result',
      detail: 'Answer proposal-1 first.',
      completed: false,
      resolution: null,
      comment: null,
      sourceSession: { id: childId, title: 'Child session' },
    },
  ]
  const items = createReferencedItemStores()
  act(() => {
    root.render(
      <ReferencedItemsContext.Provider value={items}>
        <MarkdownSessionLinksProvider sessions={[]} isMobile={false}>
          {messages.map((message) => (
            <ConversationMessageRow
              key={message.type}
              actions={null}
              actionsReady={false}
              isMobile={false}
              message={message}
              pendingAction={null}
              openInTerminalStatus={null}
              onAction={() => Promise.resolve(false)}
              onOpenInTerminal={() => undefined}
              onSelectSession={() => undefined}
              sessionEngine="claude"
              sessionId="sample-session"
            />
          ))}
        </MarkdownSessionLinksProvider>
      </ReferencedItemsContext.Provider>,
    )
  })
  await settle()
  act(() => {
    container.querySelector<HTMLButtonElement>('.chat-peer-toggle')?.click()
  })
  await settle()

  const cardLinks = () =>
    Array.from(container.querySelectorAll('a[href*="message="]'), (link) => ({
      href: link.getAttribute('href'),
      // The paragraph around the link, where the title must appear only once.
      text: link.closest('p')?.textContent,
    }))
  expect(cardLinks()).toEqual([
    {
      href: '?session=sample-session&message=proposal-4',
      text: `proposal-4${title} chose In the config file`,
    },
    {
      href: `?session=${senderId}&message=proposal-4`,
      text: `See proposal-4${title}.`,
    },
    {
      href: `?session=${childId}&message=proposal-1`,
      text: `Answer proposal-1${title} first.`,
    },
  ])
})

it.each([
  { state: 'closed', color: 'rgb(248, 113, 113)' },
  { state: 'merged', color: 'rgb(163, 113, 247)' },
] as const)(
  'colors the icon and the card state of a $state pull request',
  async ({ state, color }) => {
    stubReferences({
      github: [
        answer({
          github: { found: [{ ...pullRequest, state }], failed: [] },
        }),
      ],
    })
    await renderMessage('sample-org/example-service#2061', { isMobile: true })

    await act(async () => userEvent.click(firstLink()))

    const colorOf = (selector: string) => {
      const element = document.querySelector(selector)
      return element === null ? null : getComputedStyle(element).color
    }
    const getActual = () => ({
      icon: colorOf('.reference-link-icon'),
      card: colorOf('.reference-card-state > strong'),
    })
    expect(getActual()).toEqual({ icon: color, card: color })
  },
)

it('shows the card in a sheet on a tap, with a button that opens tq', async () => {
  stubReferences({
    tasks: [answer({ tasks: { found: [task], failed: [] } })],
    taskSessions: [taskSessionsAnswer([])],
  })
  await renderMessage('tq-2048', { isMobile: true })

  await act(async () => userEvent.click(firstLink()))
  await settle()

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
    card: `tq-2048${task.title}To doP2notifyconfigSessionsNo open or recently closed sessionsOpen in tq ↗`,
    button: { href: taskUrl, target: '_blank' },
  })
})

function taskSessionsAnswer(sessions: Session[]) {
  return answer({
    taskSessions: {
      found: [{ number: task.number, sessions }],
      failed: [],
    },
  })
}

function sessionsSection() {
  const section = document.querySelector('section[aria-label="Sessions"]')
  const status = section?.querySelector('[role="status"]')
  return {
    status:
      status?.getAttribute('aria-label') ?? status?.textContent ?? undefined,
    rows: Array.from(section?.querySelectorAll('li') ?? [], (row) => [
      row.querySelector('svg')?.getAttribute('aria-label'),
      ...Array.from(row.querySelectorAll('span'), (span) => span.textContent),
    ]),
    more: section?.querySelector('.task-sessions-more')?.textContent,
  }
}

async function tapFirstLink() {
  await act(async () => userEvent.click(firstLink()))
  await settle()
}

it('asks for the sessions of a task only once its card is shown', async () => {
  let respond: (response: Response) => void = () => undefined
  const fetcher = stubReferences({
    tasks: [answer({ tasks: { found: [task], failed: [] } })],
    taskSessions: [
      new Promise<Response>((resolve) => {
        respond = resolve
      }),
    ],
  })
  const requests = () => fetcher.mock.calls.map(([, init]) => init?.body)
  await renderMessage('tq-2048')
  const requestsBefore = requests()

  await act(async () => {
    await userEvent.hover(firstLink())
    await new Promise((resolve) => setTimeout(resolve, 250))
  })
  const loading = sessionsSection()
  respond(taskSessionsAnswer([]))
  await settle()

  const getActual = () => ({
    requestsBefore,
    requests: requests(),
    loading,
  })
  const tasksRequest = JSON.stringify({ tasks: [2048], wait: true })
  expect(getActual()).toEqual({
    requestsBefore: [tasksRequest],
    requests: [
      tasksRequest,
      JSON.stringify({ taskSessions: [2048], wait: true }),
    ],
    loading: { status: 'Loading sessions', rows: [], more: undefined },
  })
})

it('lists open sessions first, with what the session list says about them', async () => {
  stubReferences({
    tasks: [answer({ tasks: { found: [task], failed: [] } })],
    taskSessions: [taskSessionsAnswer(fewSessions())],
  })
  // The list has this one as closed, under a newer title.
  await renderMessage('tq-2048', {
    isMobile: true,
    sessions: [
      {
        id: 'question-1',
        title: 'Pick a new retry limit',
        repo: '',
        task: null,
        endedAt: null,
      },
    ],
  })

  await tapFirstLink()

  expect(sessionsSection()).toEqual({
    status: undefined,
    rows: [
      [
        'Working',
        'Read the retry limit and the wait from the config file',
        '12m',
      ],
      ['Closed', 'Pick a new retry limit', '4m'],
      ['Closed', 'Count the retries', '3h'],
    ],
    more: undefined,
  })
})

it.each([
  { open: 6, closed: 2, more: '3 more' },
  { open: 1, closed: 11, more: '7 more, all closed' },
])(
  'lists five sessions and counts the rest as "$more"',
  async ({ open, closed, more }) => {
    const sessions = Array.from({ length: open + closed }, (_, index) =>
      relatedSession(
        `0000000${index.toString(16)}-untitled`,
        '',
        index < open ? 'working' : 'closed',
        index + 1,
      ),
    )
    stubReferences({
      tasks: [answer({ tasks: { found: [task], failed: [] } })],
      taskSessions: [taskSessionsAnswer(sessions.toReversed())],
    })
    await renderMessage('tq-2048', { isMobile: true })

    await tapFirstLink()

    const getActual = () => ({
      ...sessionsSection(),
      pressable: document.querySelectorAll(
        'section[aria-label="Sessions"] :is(a, button)',
      ).length,
      pressableAroundMore: document
        .querySelector('.task-sessions-more')
        ?.closest('a, button'),
    })
    expect(getActual()).toEqual({
      status: undefined,
      rows: Array.from({ length: 5 }, (_, index) => [
        index < open ? 'Working' : 'Closed',
        `0000000${String(index)}`,
        `${String(index + 1)}m`,
      ]),
      more,
      pressable: 5,
      pressableAroundMore: null,
    })
  },
)

it('asks again for sessions that could not be loaded when the card is shown again', async () => {
  stubReferences({
    tasks: [answer({ tasks: { found: [task], failed: [] } })],
    taskSessions: [new Response(null, { status: 500 }), taskSessionsAnswer([])],
  })
  await renderMessage('tq-2048', { isMobile: true })

  await tapFirstLink()
  const first = sessionsSection()
  await act(async () => userEvent.keyboard('{Escape}'))
  await tapFirstLink()

  const getActual = () => ({ first, second: sessionsSection() })
  expect(getActual()).toEqual({
    first: { status: 'Could not load the sessions', rows: [], more: undefined },
    second: {
      status: 'No open or recently closed sessions',
      rows: [],
      more: undefined,
    },
  })
})

const surfaces = [
  { surface: 'card', isMobile: false },
  { surface: 'sheet', isMobile: true },
]

async function showTaskCard(isMobile: boolean) {
  await act(async () => {
    if (isMobile) {
      await userEvent.click(firstLink())
      return
    }
    await userEvent.hover(firstLink())
    await new Promise((resolve) => setTimeout(resolve, 250))
  })
  await settle()
}

const rowTitle = 'Raise the retry limit'
const runningRow = relatedSession('row-1', rowTitle, 'working', 2)
const listedRow: SessionLinkTarget = {
  id: 'row-1',
  title: rowTitle,
  repo: '',
  task: null,
}

function rowLink() {
  const link = Array.from(
    document.querySelectorAll<HTMLAnchorElement>(
      'section[aria-label="Sessions"] a',
    ),
  ).find((row) => row.textContent.startsWith(rowTitle))
  if (link === undefined) throw new Error('Expected a session row')
  return link
}

// Shows the card of a task whose sessions are the given one and another.
async function showSessionRow(
  isMobile: boolean,
  session: Session,
  listed: SessionLinkTarget[] = [],
) {
  stubReferences({
    tasks: [answer({ tasks: { found: [task], failed: [] } })],
    taskSessions: [
      taskSessionsAnswer([
        relatedSession('other-1', 'Count the retries', 'working', 1),
        session,
      ]),
    ],
  })
  const app = {
    openReferenced: vi.fn<(id: string) => void>(),
    onSelectSession: vi.fn<(id: string) => void>(),
    onClickAround: vi.fn<() => void>(),
  }
  await renderMessage('tq-2048', { isMobile, sessions: listed, app })
  await showTaskCard(isMobile)
  return app
}

function afterRowClick(app: Awaited<ReturnType<typeof showSessionRow>>) {
  return {
    card: document.querySelector('.reference-card'),
    view: app.onSelectSession.mock.calls,
    app: app.openReferenced.mock.calls,
    around: app.onClickAround.mock.calls,
  }
}

const rowOpenCases = [
  {
    name: 'a listed running session through the view',
    session: runningRow,
    listed: [listedRow],
    view: [['row-1']],
    app: [],
  },
  {
    name: 'a session the list does not show through the app',
    session: runningRow,
    listed: [],
    view: [],
    app: [['row-1']],
  },
  {
    name: 'a closed session through the app',
    session: relatedSession('row-1', rowTitle, 'closed', 2),
    listed: [],
    view: [],
    app: [['row-1']],
  },
  {
    name: 'a listed session that has ended through the app',
    session: runningRow,
    listed: [{ ...listedRow, isEnded: true }],
    view: [],
    app: [['row-1']],
  },
]

it.each(
  surfaces.flatMap((surface) =>
    rowOpenCases.map((openCase) => ({ ...surface, ...openCase })),
  ),
)(
  'closes the $surface on a press of a row and opens $name',
  async ({ isMobile, session, listed, view, app: opened }) => {
    const app = await showSessionRow(isMobile, session, listed)
    // Taken while capturing, as the row stops the click from propagating.
    const clicks: Event[] = []
    document.addEventListener('click', (click) => clicks.push(click), {
      capture: true,
      once: true,
    })

    await act(async () => userEvent.click(rowLink()))
    await settle()

    const getActual = () => ({
      // Otherwise the browser also opens the row in a new tab.
      defaultPrevented: clicks.map((click) => click.defaultPrevented),
      ...afterRowClick(app),
    })
    expect(getActual()).toEqual({
      defaultPrevented: [true],
      card: null,
      view,
      app: opened,
      around: [],
    })
  },
)

it.each(
  surfaces.flatMap((surface) => [
    { ...surface, key: 'Meta', modifiers: { metaKey: true } },
    { ...surface, key: 'Control', modifiers: { ctrlKey: true } },
  ]),
)(
  'closes the $surface on a $key-click of a row and leaves it to the browser',
  async ({ isMobile, modifiers }) => {
    const app = await showSessionRow(isMobile, runningRow, [listedRow])
    const link = rowLink()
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
      href: link.getAttribute('href'),
      target: link.target,
      ...afterRowClick(app),
    })
    expect(getActual()).toEqual({
      defaultPrevented: false,
      href: '?session=row-1&screen=conversation',
      target: '_blank',
      card: null,
      view: [],
      app: [],
      around: [],
    })
  },
)

it.each([
  { surface: 'card', isMobile: false, height: 28, hover: 'rgb(47, 47, 51)' },
  { surface: 'sheet', isMobile: true, height: 44, hover: 'rgba(0, 0, 0, 0)' },
])(
  'draws the session rows of the $surface $height px high, with lines between',
  async ({ isMobile, height, hover }) => {
    stubReferences({
      tasks: [answer({ tasks: { found: [task], failed: [] } })],
      taskSessions: [taskSessionsAnswer(fewSessions())],
    })
    await renderMessage('tq-2048', { isMobile })
    await showTaskCard(isMobile)
    const card = document.querySelector<HTMLElement>('.reference-card')
    const rows = Array.from(
      document.querySelectorAll<HTMLElement>(
        'section[aria-label="Sessions"] li',
      ),
    )
    const first = rows[0]?.querySelector('a')
    if (card === null || first === null || first === undefined) {
      throw new Error('Expected session rows')
    }

    await act(async () => userEvent.hover(first))

    const getActual = () =>
      rows.map((row) => {
        const link = row.querySelector('a')
        const { borderTopWidth, borderTopColor } = getComputedStyle(row)
        return {
          height: link?.offsetHeight,
          line:
            borderTopWidth === '0px'
              ? null
              : `${borderTopWidth} ${borderTopColor}`,
          background:
            link === null ? null : getComputedStyle(link).backgroundColor,
          reachesEdges: row.offsetWidth === card.clientWidth,
        }
      })
    const row = (line: string | null, background: string) => ({
      height,
      line,
      background,
      reachesEdges: true,
    })
    const line = '1px rgb(42, 42, 46)'
    expect(getActual()).toEqual([
      row(null, hover),
      row(line, 'rgba(0, 0, 0, 0)'),
      row(line, 'rgba(0, 0, 0, 0)'),
    ])
  },
)

it('shows a proposal title with code and reference IDs, written once, in its link and sheet', async () => {
  const reference = '11111111-1111-4111-8111-111111111111/proposal-4'
  const title =
    '`retry()` limit in https://github.com/sample-org/example-service/pull/2061 or tq-2048'
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>(() =>
      Promise.resolve(
        answer({
          cards: {
            found: [{ reference, title, state: 'waiting' }],
            failed: [],
          },
        }),
      ),
    ),
  )
  await renderMessage(`${reference} ${title} chose the config file`, {
    isMobile: true,
  })

  await act(async () => userEvent.click(firstLink()))
  await settle()

  const shown =
    '<span class="markdown-message markdown-title"><code>retry()</code> limit in sample-org/example-service#2061 or tq-2048</span>'
  const getActual = () => ({
    message: container.querySelector('.markdown-message p')?.textContent,
    link: container.querySelector('.reference-link-title')?.innerHTML,
    sheet: document.querySelector('.reference-card-title')?.innerHTML,
  })
  expect(getActual()).toEqual({
    message: `${reference}retry() limit in sample-org/example-service#2061 or tq-2048 chose the config file`,
    link: shown,
    sheet: shown,
  })
})
