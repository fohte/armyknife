import '#index.css'

import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { AppWorkspaceSessionConfirmations } from '#app-workspace-session-confirmations'
import {
  createSessionElapsedStore,
  type SessionElapsedStore,
  SessionElapsedStoreProvider,
} from '#components/session-elapsed-context'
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

const workingSession: Session = {
  ...idleSession,
  category: 'in_progress',
  activityStatus: 'working',
  kind: null,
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
const oneTodoBody =
  'It is waiting for you to do this to-do. Closing ends the session and withdraws it.'
const severalTodosBody =
  'It is waiting for you to do these to-dos. Closing ends the session and withdraws them.'
const stoppedBody =
  'It stopped without asking you anything. Closing ends the session.'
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
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

function open(
  closing: Session,
  store?: SessionElapsedStore,
  isMobile = false,
  children: readonly Session[] = [],
) {
  act(() => {
    const confirmation = (
      <AppWorkspaceSessionConfirmations
        isMobile={isMobile}
        closeConfirmationSession={closing}
        closeConfirmationChildren={children}
        discardConfirmation={undefined}
        onCancelClose={() => undefined}
        onConfirmClose={() => undefined}
        onCancelDiscard={() => undefined}
        onConfirmDiscard={() => undefined}
      />
    )
    root?.render(
      store === undefined ? (
        confirmation
      ) : (
        <SessionElapsedStoreProvider store={store}>
          {confirmation}
        </SessionElapsedStoreProvider>
      ),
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

function todoDialog() {
  return {
    title: document.querySelector('.session-close-confirmation > h2')
      ?.textContent,
    paragraphs: texts('.session-close-confirmation > p'),
    todoLabel: document
      .querySelector('[aria-label="To-dos"]')
      ?.getAttribute('aria-label'),
    todos: texts('[aria-label="To-dos"] li'),
    running: texts(
      '.session-close-confirmation-running:not(.session-close-confirmation-todos) li',
    ),
    confirm: texts('.confirm-dialog-actions button').at(-1),
  }
}

it.each([
  {
    name: 'desktop Close session',
    closing: idleSession,
    isMobile: false,
    confirmLabel: 'Close session',
  },
  {
    name: 'iPhone Close session',
    closing: idleSession,
    isMobile: true,
    confirmLabel: 'Close session',
  },
  {
    name: 'desktop Stop and close',
    closing: workingSession,
    isMobile: false,
    confirmLabel: 'Stop and close',
  },
  {
    name: 'iPhone Stop and close',
    closing: workingSession,
    isMobile: true,
    confirmLabel: 'Stop and close',
  },
  {
    name: 'Close only this one with living children',
    closing: workingSession,
    children: [{ ...idleSession, id: 'child-session', title: 'A child' }],
    isMobile: false,
    confirmLabel: 'Close only this one',
  },
])(
  '$name uses the white primary action style',
  ({ closing, children = [], isMobile, confirmLabel }) => {
    open(closing, undefined, isMobile, children)

    const confirm = document.querySelector<HTMLButtonElement>(
      '.confirm-dialog-confirm',
    )
    const style = confirm === null ? null : getComputedStyle(confirm)
    expect(
      style === null
        ? null
        : {
            label: confirm?.textContent,
            backgroundColor: style.backgroundColor,
            borderColor: style.borderTopColor,
            color: style.color,
            fontWeight: style.fontWeight,
          },
    ).toEqual({
      label: confirmLabel,
      backgroundColor: 'rgb(250, 250, 250)',
      borderColor: 'rgb(250, 250, 250)',
      color: 'rgb(10, 10, 10)',
      fontWeight: '700',
    })
  },
)

it('lists one waiting to-do in its own scrollable group', () => {
  open({
    ...idleSession,
    kind: 'Todo',
    waitingItems: [
      {
        kind: 'Todo',
        since: '2035-01-01T00:00:00Z',
        title: 'Write the sample summary',
      },
      {
        kind: 'Question',
        since: '2035-01-01T00:00:00Z',
        title: 'A separate question',
      },
    ],
  })

  const group = document.querySelector<HTMLElement>('[aria-label="To-dos"]')
  const title = group?.querySelector('li > span')
  const snapshot = () => ({
    ...todoDialog(),
    focusable: group?.tabIndex,
    maxHeight: group === null ? null : getComputedStyle(group).maxHeight,
    overflowY: group === null ? null : getComputedStyle(group).overflowY,
    titleWrap: title == null ? null : getComputedStyle(title).overflowWrap,
    titleFlexGrow: title == null ? null : getComputedStyle(title).flexGrow,
    titleMinWidth: title == null ? null : getComputedStyle(title).minWidth,
  })
  expect(snapshot()).toEqual({
    title: 'Close before doing the to-do?',
    paragraphs: [oneTodoBody, '↵ Close session · Esc Cancel'],
    todoLabel: 'To-dos',
    todos: ['Write the sample summary'],
    running: [],
    confirm: 'Close session',
    focusable: 0,
    maxHeight: '158px',
    overflowY: 'auto',
    titleWrap: 'anywhere',
    titleFlexGrow: '1',
    titleMinWidth: '0px',
  })
})

it.each([
  {
    name: 'one to-do',
    count: 1,
    todos: ['First task'],
    title: 'Close with a to-do left?',
    description:
      'You set this to-do aside for later. Closing ends the session and withdraws it.',
  },
  {
    name: 'multiple to-dos',
    count: 3,
    todos: ['First task', 'Second task', 'Third task'],
    title: 'Close with 3 to-dos left?',
    description:
      'You set these to-dos aside for later. Closing ends the session and withdraws them.',
  },
])(
  'lists $name set aside in a Done session',
  ({ count, todos, title, description }) => {
    open({
      ...idleSession,
      category: 'done',
      kind: 'Todo',
      todoLaterCount: count,
      unlistedWaitingItems: [
        { kind: 'Todo', since: '2035-01-01T00:00:00Z', title: 'First task' },
        ...(count === 3
          ? [
              {
                kind: 'Review' as const,
                since: '2035-01-01T00:00:01Z',
                title: 'Review item',
              },
              {
                kind: 'Todo' as const,
                since: '2035-01-01T00:00:02Z',
                title: 'Second task',
              },
              {
                kind: 'Todo' as const,
                since: '2035-01-01T00:00:03Z',
                title: 'Third task',
              },
            ]
          : [
              {
                kind: 'Review' as const,
                since: '2035-01-01T00:00:01Z',
                title: 'Review item',
              },
            ]),
      ],
    })

    expect(todoDialog()).toEqual({
      title,
      paragraphs: [description, shortcuts],
      todoLabel: 'To-dos',
      todos,
      running: [],
      confirm: 'Close session',
    })
  },
)

it('places Done child sessions before to-dos set aside for later', () => {
  open(
    {
      ...idleSession,
      category: 'done',
      kind: 'Todo',
      todoLaterCount: 1,
      unlistedWaitingItems: [
        { kind: 'Todo', since: '2035-01-01T00:00:00Z', title: 'First task' },
      ],
    },
    undefined,
    false,
    [{ ...idleSession, id: 'child-session', title: 'Child session' }],
  )

  const order = [
    ...document.querySelectorAll(
      '.session-close-confirmation > :is(h2, p, [aria-label="To-dos"], .session-close-confirmation-child-sessions)',
    ),
  ].map((element) =>
    element.matches('.session-close-confirmation-shortcuts')
      ? element.textContent
      : element.className || element.textContent,
  )
  const snapshot = () => ({
    order,
    todos: texts('[aria-label="To-dos"] li'),
    buttons: texts('.confirm-dialog-actions button'),
  })
  expect(snapshot()).toEqual({
    order: [
      'Close with a child session still open?',
      'This session is done, but the session it started is still open. Close all also closes the sessions it started.',
      'session-close-confirmation-running session-close-confirmation-child-sessions',
      'You set this to-do aside for later. Closing ends the session and withdraws it.',
      'session-close-confirmation-running session-close-confirmation-todos',
      '↵ Close only this one · Esc Cancel',
    ],
    todos: ['First task'],
    buttons: ['Cancel', 'Close all', 'Close only this one'],
  })
})

it.each([
  {
    name: 'one child session',
    children: [
      {
        ...idleSession,
        id: 'working-child',
        category: 'in_progress' as const,
        activityStatus: 'working' as const,
        kind: null,
        title: 'Working child',
      },
    ],
    title: 'Close with a child session still open?',
    description:
      'This session is done, but the session it started is still open. Close all also closes the sessions it started.',
    heading: 'Child sessions (1)',
    rows: [{ title: 'Working child', state: 'Working' }],
  },
  {
    name: 'two child sessions',
    children: [
      {
        ...idleSession,
        id: 'working-child',
        category: 'in_progress' as const,
        activityStatus: 'working' as const,
        kind: null,
        title: 'Working child',
      },
      {
        ...idleSession,
        id: 'question-child',
        category: 'needs_action' as const,
        activityStatus: 'waiting' as const,
        kind: 'Question' as const,
        title: 'Question child',
      },
    ],
    title: 'Close with 2 child sessions still open?',
    description:
      'This session is done, but the sessions it started are still open. Close all also closes the sessions they started.',
    heading: 'Child sessions (2)',
    rows: [
      { title: 'Working child', state: 'Working' },
      { title: 'Question child', state: 'Question' },
    ],
  },
])(
  'shows Done copy and every state for $name',
  ({ children, title, description, heading, rows }) => {
    open(
      { ...idleSession, category: 'done', activityStatus: 'stopped' },
      undefined,
      false,
      children,
    )

    const group = document.querySelector<HTMLElement>(
      '[aria-label="Child sessions"]',
    )
    const snapshot = () => ({
      title: document.querySelector('.session-close-confirmation > h2')
        ?.textContent,
      paragraphs: texts('.session-close-confirmation > p'),
      groupLabel: group?.getAttribute('aria-label'),
      heading: group?.querySelector(
        '.session-close-confirmation-running-heading',
      )?.textContent,
      rows: Array.from(group?.querySelectorAll('li') ?? [], (row) => {
        const title = row.querySelector<HTMLElement>('span:first-child')
        const stateName = row.querySelector<HTMLElement>(
          '.session-row-status--confirmation > span:last-child',
        )
        return {
          title: title?.textContent,
          titleColor: title === null ? null : getComputedStyle(title).color,
          titleWeight:
            title === null ? null : getComputedStyle(title).fontWeight,
          titleOverflowWrap:
            title === null ? null : getComputedStyle(title).overflowWrap,
          state: row.querySelector('.session-row-status--confirmation')
            ?.textContent,
          stateNameColor:
            stateName === null ? null : getComputedStyle(stateName).color,
          alignment: getComputedStyle(row).alignItems,
        }
      }),
      buttons: texts('.confirm-dialog-actions button'),
      focus: document.activeElement?.textContent,
    })
    expect(snapshot()).toEqual({
      title,
      paragraphs: [description, '↵ Close only this one · Esc Cancel'],
      groupLabel: 'Child sessions',
      heading,
      rows: rows.map((row) => ({
        ...row,
        titleColor: 'rgb(212, 212, 216)',
        titleWeight: '400',
        titleOverflowWrap: 'anywhere',
        stateNameColor:
          row.state === 'Working' ? 'rgb(96, 165, 250)' : 'rgb(251, 191, 36)',
        alignment: 'baseline',
      })),
      buttons: ['Cancel', 'Close all', 'Close only this one'],
      focus: 'Close only this one',
    })
  },
)

it.each([
  {
    name: 'one child session',
    children: [{ ...idleSession, id: 'child-session', title: 'A child' }],
    explanation: 'Close all also closes the sessions it started.',
  },
  {
    name: 'several child sessions',
    children: [
      { ...idleSession, id: 'first-child', title: 'First child' },
      { ...idleSession, id: 'second-child', title: 'Second child' },
    ],
    explanation: 'Close all also closes the sessions they started.',
  },
])(
  'adds the child explanation and list after non-Done content for $name',
  ({ children, explanation }) => {
    open(workingSession, undefined, false, children)

    const snapshot = () => ({
      title: document.querySelector('.session-close-confirmation > h2')
        ?.textContent,
      paragraphs: texts('.session-close-confirmation > p'),
      childHeading: texts(
        '.session-close-confirmation-child-sessions .session-close-confirmation-running-heading',
      ),
      childRows: Array.from(
        document.querySelectorAll(
          '.session-close-confirmation-child-sessions li > span:first-child',
        ),
        (title) => title.textContent,
      ),
      confirm: texts('.confirm-dialog-confirm'),
    })
    expect(snapshot()).toEqual({
      title: 'Stop and close this session?',
      paragraphs: [
        'It is working now. Closing stops the work in progress and ends the session.',
        explanation,
        '↵ Close only this one · Esc Cancel',
      ],
      childHeading: [`Child sessions (${String(children.length)})`],
      childRows: children.map((child) => child.title),
      confirm: ['Close only this one'],
    })
  },
)

it('uses the close button colors on desktop', () => {
  const child = { ...idleSession, id: 'child-session', title: 'A child' }
  open(workingSession, undefined, false, [child])

  const buttons = Array.from(
    document.querySelectorAll<HTMLButtonElement>(
      '.confirm-dialog-actions button',
    ),
  )
  const desktop = buttons.map((button) => {
    const style = getComputedStyle(button)
    return {
      label: button.textContent,
      borderColor: style.borderTopColor,
      backgroundColor: style.backgroundColor,
      color: style.color,
    }
  })
  const positions = buttons.map((button) => {
    const { left, right, top } = button.getBoundingClientRect()
    return { label: button.textContent, left, right, top }
  })
  const actions = document.querySelector<HTMLElement>(
    '.session-close-confirmation .confirm-dialog-actions',
  )
  const cancel = positions.find((position) => position.label === 'Cancel')
  const closeAll = positions.find((position) => position.label === 'Close all')
  const closeOnly = positions.find(
    (position) => position.label === 'Close only this one',
  )
  const snapshot = () => ({
    buttons: desktop,
    sameRow:
      positions.length === 3 &&
      Math.max(...positions.map(({ top }) => top)) -
        Math.min(...positions.map(({ top }) => top)) <
        1,
    cancelAtLeftEdge:
      cancel !== undefined &&
      actions !== null &&
      Math.abs(cancel.left - actions.getBoundingClientRect().left) < 1,
    closeOnlyIsRightmost:
      closeAll !== undefined &&
      closeOnly !== undefined &&
      closeOnly.right > closeAll.right,
  })
  expect(snapshot()).toEqual({
    buttons: [
      {
        label: 'Cancel',
        borderColor: 'rgb(42, 42, 42)',
        backgroundColor: 'rgba(0, 0, 0, 0)',
        color: 'rgb(212, 212, 216)',
      },
      {
        label: 'Close all',
        borderColor: 'rgb(63, 63, 70)',
        backgroundColor: 'rgba(0, 0, 0, 0)',
        color: 'rgb(250, 250, 250)',
      },
      {
        label: 'Close only this one',
        borderColor: 'rgb(250, 250, 250)',
        backgroundColor: 'rgb(250, 250, 250)',
        color: 'rgb(10, 10, 10)',
      },
    ],
    sameRow: true,
    cancelAtLeftEdge: true,
    closeOnlyIsRightmost: true,
  })
})

it('stacks the three iPhone actions and uses the sheet button colors', () => {
  const child = { ...idleSession, id: 'child-session', title: 'A child' }
  open(workingSession, undefined, true, [child])
  const buttons = Array.from(
    document.querySelectorAll<HTMLButtonElement>(
      '.confirm-dialog-actions button',
    ),
  )
  const positions = buttons.map((button) => {
    const { left, right, top } = button.getBoundingClientRect()
    return { label: button.textContent, left, right, top }
  })
  const snapshot = () => {
    const styledButtons = buttons
      .map((button) => ({
        label: button.textContent,
        borderColor: getComputedStyle(button).borderTopColor,
        backgroundColor: getComputedStyle(button).backgroundColor,
        color: getComputedStyle(button).color,
        top: button.getBoundingClientRect().top,
      }))
      .sort((left, right) => left.top - right.top)
    const positionsByTop = [...positions].sort(
      (left, right) => left.top - right.top,
    )
    const [first, second, third] = positionsByTop
    return {
      buttons: styledButtons.map((button) => ({
        label: button.label,
        borderColor: button.borderColor,
        backgroundColor: button.backgroundColor,
        color: button.color,
      })),
      oneColumn:
        positions.length === 3 &&
        Math.max(...positions.map(({ left }) => left)) -
          Math.min(...positions.map(({ left }) => left)) <
          1 &&
        Math.max(...positions.map(({ right }) => right)) -
          Math.min(...positions.map(({ right }) => right)) <
          1,
      topToBottom:
        first !== undefined &&
        second !== undefined &&
        third !== undefined &&
        first.top < second.top &&
        second.top < third.top,
    }
  }
  expect(snapshot()).toEqual({
    buttons: [
      {
        label: 'Close only this one',
        borderColor: 'rgb(250, 250, 250)',
        backgroundColor: 'rgb(250, 250, 250)',
        color: 'rgb(10, 10, 10)',
      },
      {
        label: 'Close all',
        borderColor: 'rgb(63, 63, 70)',
        backgroundColor: 'rgba(0, 0, 0, 0)',
        color: 'rgb(250, 250, 250)',
      },
      {
        label: 'Cancel',
        borderColor: 'rgb(63, 63, 70)',
        backgroundColor: 'rgba(0, 0, 0, 0)',
        color: 'rgb(250, 250, 250)',
      },
    ],
    oneColumn: true,
    topToBottom: true,
  })
})

it('places non-Done child sessions below the current to-do content', () => {
  open(
    {
      ...idleSession,
      kind: 'Todo',
      waitingItems: [
        {
          kind: 'Todo',
          since: '2035-01-01T00:00:00Z',
          title: 'Write the sample summary',
        },
      ],
    },
    undefined,
    false,
    [{ ...idleSession, id: 'child-session', title: 'Child session' }],
  )

  const order = [
    ...document.querySelectorAll(
      '.session-close-confirmation > :is(h2, p, [aria-label="To-dos"], .session-close-confirmation-child-sessions)',
    ),
  ].map((element) =>
    element.matches('[aria-label="To-dos"]') ||
    element.matches('.session-close-confirmation-child-sessions')
      ? element.className
      : element.textContent,
  )
  const snapshot = () => ({
    order,
    todos: texts('[aria-label="To-dos"] li'),
    childHeading: texts(
      '.session-close-confirmation-child-sessions .session-close-confirmation-running-heading',
    ),
    childTitles: texts(
      '.session-close-confirmation-child-sessions li > span:first-child',
    ),
  })
  expect(snapshot()).toEqual({
    order: [
      'Close before doing the to-do?',
      oneTodoBody,
      'session-close-confirmation-running session-close-confirmation-todos',
      'Close all also closes the sessions it started.',
      'session-close-confirmation-running session-close-confirmation-child-sessions',
      shortcuts.replace('Close session', 'Close only this one'),
    ],
    todos: ['Write the sample summary'],
    childHeading: ['Child sessions (1)'],
    childTitles: ['Child session'],
  })
})

it('keeps the child-free desktop close confirmation colors', () => {
  open(idleSession)

  const description = document.querySelector<HTMLElement>(
    '.session-close-confirmation > p:not(.session-close-confirmation-shortcuts)',
  )
  const cancel = document.querySelector<HTMLButtonElement>(
    '.session-close-confirmation .confirm-dialog-cancel',
  )
  const snapshot = () => ({
    bodyColor:
      description === null ? null : getComputedStyle(description).color,
    cancel:
      cancel === null
        ? null
        : {
            borderColor: getComputedStyle(cancel).borderTopColor,
            backgroundColor: getComputedStyle(cancel).backgroundColor,
            color: getComputedStyle(cancel).color,
          },
  })
  expect(snapshot()).toEqual({
    bodyColor: 'rgb(212, 212, 216)',
    cancel: {
      borderColor: 'rgb(42, 42, 42)',
      backgroundColor: 'rgba(0, 0, 0, 0)',
      color: 'rgb(212, 212, 216)',
    },
  })
})

it('keeps the to-do group scrollable within the mobile sheet height', () => {
  open(
    {
      ...idleSession,
      kind: 'Todo',
      waitingItems: [
        {
          kind: 'Todo',
          since: '2035-01-01T00:00:00Z',
          title: 'A sample to-do title',
        },
      ],
    },
    undefined,
    true,
  )

  const group = document.querySelector<HTMLElement>('[aria-label="To-dos"]')
  const snapshot = () => ({
    title: document.querySelector('.session-close-confirmation > h2')
      ?.textContent,
    maxHeight: group === null ? null : getComputedStyle(group).maxHeight,
    overflowY: group === null ? null : getComputedStyle(group).overflowY,
    focusable: group?.tabIndex,
  })
  expect(snapshot()).toEqual({
    title: 'Close before doing the to-do?',
    maxHeight: '188px',
    overflowY: 'auto',
    focusable: 0,
  })
})

it.each([
  { name: 'a regular close', closing: idleSession, children: [] },
  {
    name: 'a stop and close',
    closing: {
      ...idleSession,
      category: 'in_progress' as const,
      activityStatus: 'working' as const,
      kind: null,
    },
    children: [],
  },
  {
    name: 'a close with child sessions',
    closing: idleSession,
    children: [{ ...idleSession, id: 'child-session', title: 'A child' }],
  },
  {
    name: 'a Done session with a to-do left',
    closing: {
      ...idleSession,
      category: 'done' as const,
      kind: 'Todo' as const,
      todoLaterCount: 1,
      unlistedWaitingItems: [
        {
          kind: 'Todo' as const,
          since: '2035-01-01T00:00:00Z',
          title: 'Sample task',
        },
      ],
    },
    children: [],
  },
])(
  'hides keyboard shortcuts in a mobile sheet for $name',
  ({ closing, children }) => {
    open(closing, undefined, true, children)

    expect(texts('.session-close-confirmation-shortcuts')).toEqual([])
  },
)

it.each([
  {
    name: 'a regular close',
    closing: idleSession,
    children: [],
    expected: '↵ Close session · Esc Cancel',
  },
  {
    name: 'a stop and close with child sessions',
    closing: {
      ...idleSession,
      category: 'in_progress' as const,
      activityStatus: 'working' as const,
      kind: null,
    },
    children: [{ ...idleSession, id: 'child-session', title: 'A child' }],
    expected: '↵ Close only this one · Esc Cancel',
  },
])(
  'keeps keyboard shortcuts in the desktop confirmation for $name',
  ({ closing, children, expected }) => {
    open(closing, undefined, false, children)

    expect(texts('.session-close-confirmation-shortcuts')).toEqual([expected])
  },
)

it('lists all waiting to-dos before the existing running work copy and list', async () => {
  open({
    ...idleSession,
    kind: 'Todo',
    activityStatus: 'working',
    runningTaskCounts: { backgroundTasks: 1, subagents: 0 },
    waitingItems: [
      {
        kind: 'Todo',
        since: '2035-01-01T00:00:00Z',
        title: 'Write the sample summary',
      },
      {
        kind: 'Todo',
        since: '2035-01-01T00:00:01Z',
        title: 'Check the sample output',
      },
    ],
    unlistedWaitingItems: [
      { kind: 'Todo', since: '2035-01-01T00:00:02Z', title: 'Later work' },
    ],
  })
  await respond(conversation([benchmark]))

  const order = [
    ...document.querySelectorAll(
      '.session-close-confirmation > :is(h2, p, [aria-label="To-dos"], [aria-label="Still running"])',
    ),
  ].map((element) => element.textContent)
  const snapshot = () => ({ ...todoDialog(), order })
  expect(snapshot()).toEqual({
    title: 'Close before doing the to-dos?',
    paragraphs: [severalTodosBody, stillWorking, oneMore, shortcuts],
    todoLabel: 'To-dos',
    todos: ['Write the sample summary', 'Check the sample output'],
    running: ['Run the sample benchmark4m 10s'],
    confirm: 'Close session',
    order: [
      'Close before doing the to-dos?',
      severalTodosBody,
      'Write the sample summaryCheck the sample output',
      stillWorking,
      oneMore,
      'Background tasks (1)Run the sample benchmark4m 10s',
      shortcuts,
    ],
  })
})

it.each([
  { name: 'a stopped request', session: { kind: 'Stopped' as const } },
  { name: 'no request kind', session: { kind: null } },
  {
    name: 'a to-do kind without a listed to-do',
    session: {
      kind: 'Todo' as const,
      waitingItems: [
        { kind: 'Stopped' as const, since: '2035-01-01T00:00:00Z' },
      ],
      unlistedWaitingItems: [
        {
          kind: 'Todo' as const,
          since: '2035-01-01T00:00:01Z',
          title: 'Later work',
        },
      ],
    },
  },
])('shows the stopped copy for $name', ({ session }) => {
  open({ ...idleSession, activityStatus: 'stopped', ...session })

  expect(todoDialog()).toEqual({
    title: 'Close this session?',
    paragraphs: [stoppedBody, shortcuts],
    todoLabel: undefined,
    todos: [],
    running: [],
    confirm: 'Close session',
  })
})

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

it.each([
  { kind: 'Todo' as const, state: 'To-do' },
  { kind: 'Stopped' as const, state: 'Stopped' },
])(
  'shows $state with the yellow square in the close confirmation',
  ({ kind, state }) => {
    open({ ...idleSession, kind })

    const status = document.querySelector<HTMLElement>(
      '.session-close-confirmation-session .session-row-status',
    )
    const mark = document.querySelector<HTMLElement>(
      '.session-close-confirmation-session .session-row-status-mark',
    )
    const snapshot = () => ({
      status: status?.textContent,
      markColor: mark === null ? null : getComputedStyle(mark).backgroundColor,
      markRadius: mark === null ? null : getComputedStyle(mark).borderRadius,
    })
    expect(snapshot()).toEqual({
      status: state,
      markColor: 'rgb(251, 191, 36)',
      markRadius: '0px',
    })
  },
)

it('shows Done with a check and muted label under the child-aware confirmation title', () => {
  const child: Session = {
    ...idleSession,
    id: 'child-session',
    title: 'A child',
  }
  act(() => {
    root?.render(
      <AppWorkspaceSessionConfirmations
        isMobile={false}
        closeConfirmationSession={{
          ...idleSession,
          category: 'done',
          kind: null,
        }}
        closeConfirmationChildren={[child]}
        discardConfirmation={undefined}
        onCancelClose={() => undefined}
        onConfirmClose={() => undefined}
        onCancelDiscard={() => undefined}
        onConfirmDiscard={() => undefined}
      />,
    )
  })

  const check = document.querySelector<HTMLElement>(
    '.session-close-confirmation-session .session-row-status-check',
  )
  const label = document.querySelector<HTMLElement>(
    '.session-close-confirmation-session .session-row-status > span:last-child',
  )
  const orderedText = [
    ...document.querySelectorAll(
      '.session-close-confirmation > :is(h2, .session-close-confirmation-session, p)',
    ),
  ]
    .sort(
      (a, b) => a.getBoundingClientRect().top - b.getBoundingClientRect().top,
    )
    .map((element) => element.textContent)
  const snapshot = () => ({
    check: check?.textContent,
    checkColor: check === null ? null : getComputedStyle(check).color,
    label: label?.textContent,
    labelColor: label === null ? null : getComputedStyle(label).color,
    orderedText,
  })
  expect(snapshot()).toEqual({
    check: '✓',
    checkColor: 'rgb(113, 113, 122)',
    label: 'Done',
    labelColor: 'rgb(161, 161, 170)',
    orderedText: [
      'Close with a child session still open?',
      '✓DoneSample question',
      'This session is done, but the session it started is still open. Close all also closes the sessions it started.',
      '↵ Close only this one · Esc Cancel',
    ],
  })
})

it('updates the Working elapsed time once per second in the close confirmation', async () => {
  vi.restoreAllMocks()
  vi.useFakeTimers()
  vi.setSystemTime(new Date('2035-01-01T00:00:30.000Z'))
  const store = createSessionElapsedStore()
  store.setStartedAt('sample-session', Date.now())
  open(
    {
      ...idleSession,
      category: 'in_progress',
      activityStatus: 'working',
      kind: null,
      elapsedSeconds: 18,
    },
    store,
  )

  const label = () =>
    document.querySelector(
      '.session-close-confirmation-session .session-row-status > span:last-child',
    )?.textContent
  expect(label()).toBe('Working · 18s')
  await act(async () => {
    await vi.advanceTimersByTimeAsync(1_000)
  })
  expect(label()).toBe('Working · 19s')
})
