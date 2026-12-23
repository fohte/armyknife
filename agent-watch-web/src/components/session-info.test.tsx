import { act, type ComponentProps } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { SessionInfo } from '#components/session-info'
import type { BackgroundTask, SessionTask } from '#types'

const backgroundTasks: BackgroundTask[] = [
  {
    id: 'fixture-build',
    description: 'Run the fixture build',
    elapsedSeconds: 2,
    kind: 'background_task',
  },
  {
    id: 'fixture-checks',
    description: 'Run the fixture checks',
    elapsedSeconds: 1,
    kind: 'background_task',
  },
]

const tasks: SessionTask[] = [
  {
    id: 'example-open-task',
    number: 2048,
    title: 'Improve request reliability',
    priority: 1,
  },
  {
    id: 'example-completed-task',
    number: 2047,
    title: 'Document request behavior',
    priority: null,
    isClosed: true,
  },
]

let container: HTMLDivElement
let root: Root
let eventSources: { url: string; closed: boolean }[]

function render(props: Partial<ComponentProps<typeof SessionInfo>> = {}) {
  act(() => {
    root.render(
      <SessionInfo
        isMobile={false}
        sessionId="fixture-session"
        pullRequestCount={0}
        onPullRequestListTarget={() => undefined}
        backgroundTasks={[]}
        tasks={[]}
        primaryTaskId={null}
        tree={null}
        onClose={() => undefined}
        {...props}
      />,
    )
  })
}

function headings() {
  return Array.from(container.querySelectorAll('h2'), (heading) =>
    heading.textContent.trim(),
  )
}

function press(text: string) {
  const button = Array.from(container.querySelectorAll('button')).find(
    (candidate) => candidate.textContent.includes(text),
  )
  if (button === undefined) throw new Error(`Expected a ${text} button`)
  act(() => {
    button.click()
  })
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  eventSources = []
  vi.stubGlobal(
    'EventSource',
    class {
      closed = false
      constructor(readonly url: string) {
        eventSources.push(this)
      }
      addEventListener() {}
      removeEventListener() {}
      close() {
        this.closed = true
      }
    },
  )
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
})

afterEach(() => {
  act(() => {
    root.unmount()
  })
  container.remove()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

it('shows only the empty message when every section is empty', () => {
  render()

  const snapshot = () => ({
    text: container.querySelector('aside')?.textContent,
    headings: headings(),
  })
  expect(snapshot()).toEqual({ text: 'No session status items.', headings: [] })
})

it.each([
  { description: 'the desktop column', isMobile: false, calls: [[]] },
  { description: 'the phone sheet', isMobile: true, calls: [] },
])(
  'offers its own close button only in $description',
  ({ isMobile, calls }) => {
    const onClose = vi.fn<() => void>()
    render({ isMobile, onClose })

    act(() => {
      container
        .querySelector<HTMLButtonElement>('[aria-label="Close session info"]')
        ?.click()
    })

    expect(onClose.mock.calls).toEqual(calls)
  },
)

it.each([
  {
    description: 'every section has items',
    props: {
      pullRequestCount: 2,
      backgroundTasks,
      tasks,
      tree: { count: 4, content: null },
    },
    expected: ['Pull requests 2', 'Running 2', 'Tasks 2', 'Tree 4'],
  },
  {
    description: 'only the tree has items and is still loading',
    props: { tree: { count: null, content: null } },
    expected: ['Tree'],
  },
])('lists the sections in order when $description', ({ props, expected }) => {
  render(props)

  expect(headings()).toEqual(expected)
})

it('keeps one row open across task outputs and completed tasks', () => {
  render({ backgroundTasks, tasks })
  const state = () => ({
    openOutputs: Array.from(
      container.querySelectorAll(
        'button[aria-expanded="true"] .session-info-row-title',
      ),
      (title) => title.textContent,
    ),
    completedTasks: container.querySelectorAll(
      '.session-tasks-panel-list > .is-completed',
    ).length,
    liveStreams: eventSources
      .filter((source) => !source.closed)
      .map((source) => source.url),
  })

  press('Run the fixture build')
  const outputOpen = state()
  press('1 completed')
  const completedOpen = state()
  press('Run the fixture checks')
  const otherOutputOpen = state()
  press('Run the fixture checks')
  const allClosed = state()

  const stream = (id: string) =>
    `/api/sessions/fixture-session/background-tasks/${id}/output/events`
  const snapshot = () => ({
    outputOpen,
    completedOpen,
    otherOutputOpen,
    allClosed,
  })
  expect(snapshot()).toEqual({
    outputOpen: {
      openOutputs: ['Run the fixture build'],
      completedTasks: 0,
      liveStreams: [stream('fixture-build')],
    },
    completedOpen: { openOutputs: [], completedTasks: 1, liveStreams: [] },
    otherOutputOpen: {
      openOutputs: ['Run the fixture checks'],
      completedTasks: 0,
      liveStreams: [stream('fixture-checks')],
    },
    allClosed: { openOutputs: [], completedTasks: 0, liveStreams: [] },
  })
})

it('scrolls to the Tasks heading once the requested tasks are loaded', () => {
  const scrolled: unknown[] = []
  vi.spyOn(Element.prototype, 'scrollIntoView').mockImplementation(function (
    this: Element,
    options,
  ) {
    scrolled.push({
      heading: this.querySelector('h2')?.textContent,
      options,
    })
  })
  const onTasksRevealed = vi.fn()

  render({ revealTasks: true, onTasksRevealed })
  render({ revealTasks: true, onTasksRevealed, tasks })

  const snapshot = () => ({ scrolled, revealed: onTasksRevealed.mock.calls })
  expect(snapshot()).toEqual({
    scrolled: [{ heading: 'Tasks 2', options: { block: 'start' } }],
    revealed: [[]],
  })
})
