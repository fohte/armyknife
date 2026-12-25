import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { BackgroundTaskElapsedStartedAtProvider } from '#components/background-task-elapsed-context'
import { ConversationStatusBand } from '#components/conversation-status-band'
import type { BackgroundTask, UntilDoneTarget } from '#types'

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
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

const pending: UntilDoneTarget = {
  id: 'fixture-pull-request',
  kind: 'github_pull_request',
  reference: 'https://github.com/example/service/pull/12',
  title: 'Bundle the sample retries',
  url: 'https://github.com/example/service/pull/12',
  state: 'waiting',
  condition: 'merged',
}
const merged: UntilDoneTarget = { ...pending, state: 'resolved' }

const tasks: BackgroundTask[] = [
  {
    id: 'fixture-task',
    description: 'Run the sample server',
    elapsedSeconds: 62,
    kind: 'background_task',
  },
]

const link = 'example/service#12 Bundle the sample retries'
const waitingItem = `${link}·Waiting for merge`
const mergedItem = `${link}·Merged`
const taskRow = 'Run the sample server · 1m 2s'
const everything = 'Show everything this session waits for'
const tasksOnly = 'Show what is running'
const subagent: BackgroundTask = {
  id: 'fixture-subagent',
  description: 'Survey the sample retry rules',
  elapsedSeconds: 150,
  kind: 'subagent',
}
const bothKinds = [...tasks, subagent]
const subagentRow = 'Survey the sample retry rules · 2m 30s'
const bothCounts = 'Background tasks (1) · Subagents (1)'
const bothHeads = ['Background tasks (1)', 'Subagents (1)']

function render({
  targets,
  backgroundTasks = tasks,
  isMobile = false,
  defaultExpanded = false,
}: {
  targets: UntilDoneTarget[]
  backgroundTasks?: BackgroundTask[]
  isMobile?: boolean
  defaultExpanded?: boolean
}) {
  act(() => {
    root.render(
      <ConversationStatusBand
        state={{ kind: 'waiting', detail: null, targets }}
        elapsedSeconds={0}
        activeTool={undefined}
        backgroundTasks={backgroundTasks}
        isMobile={isMobile}
        defaultExpanded={defaultExpanded}
      />,
    )
  })
}

function texts(selector: string) {
  return Array.from(
    container.querySelectorAll(selector),
    (element) => element.textContent,
  )
}

function snapshot() {
  return {
    head: texts('.waiting-targets-band-head'),
    next: texts('.waiting-targets-band-next'),
    toggle:
      container.querySelector('button')?.getAttribute('aria-label') ?? null,
    targets: texts('.waiting-targets-band-list li'),
    tasksHead: texts('.waiting-targets-band-tasks-head'),
    tasks: texts('.waiting-targets-band-tasks li'),
    foot: texts('.waiting-targets-band-foot'),
  }
}

const closed = { targets: [], tasksHead: [], tasks: [], foot: [] }

it.each([
  {
    name: 'one target, closed',
    props: { targets: [pending] },
    expected: {
      ...closed,
      head: ['Waiting for merge·Resumes automatically·Background tasks (1)'],
      next: [link],
      toggle: tasksOnly,
    },
  },
  {
    name: 'one target, opened',
    props: { targets: [pending], defaultExpanded: true },
    expected: {
      ...closed,
      head: ['Waiting for merge·Resumes automatically·Background tasks (1)'],
      next: [link],
      toggle: tasksOnly,
      tasks: [taskRow],
    },
  },
  {
    name: 'one target on mobile, closed',
    props: { targets: [pending], isMobile: true },
    expected: {
      ...closed,
      head: ['Waiting for merge·Background tasks (1)'],
      next: [link],
      toggle: tasksOnly,
    },
  },
  {
    name: 'one target on mobile, opened',
    props: { targets: [pending], isMobile: true, defaultExpanded: true },
    expected: {
      ...closed,
      head: ['Waiting for merge·Background tasks (1)'],
      next: [link],
      toggle: tasksOnly,
      tasks: [taskRow],
      foot: ['Resumes automatically'],
    },
  },
  {
    name: 'two targets, closed',
    props: { targets: [merged, pending] },
    expected: {
      ...closed,
      head: ['Waiting·1 of 2 done·Resumes automatically·Background tasks (1)'],
      next: [link],
      toggle: everything,
    },
  },
  {
    name: 'two targets, opened',
    props: { targets: [merged, pending], defaultExpanded: true },
    expected: {
      head: ['Waiting·1 of 2 done·Resumes automatically·Background tasks (1)'],
      next: [],
      toggle: everything,
      targets: [mergedItem, waitingItem],
      tasksHead: ['Background tasks (1)'],
      tasks: [taskRow],
      foot: [],
    },
  },
  {
    name: 'two targets on mobile, closed',
    props: { targets: [merged, pending], isMobile: true },
    expected: {
      ...closed,
      head: ['Waiting·1 of 2 done·Background tasks (1)'],
      next: [link],
      toggle: everything,
    },
  },
  {
    name: 'two targets on mobile, opened',
    props: {
      targets: [merged, pending],
      isMobile: true,
      defaultExpanded: true,
    },
    expected: {
      head: ['Waiting·1 of 2 done·Background tasks (1)'],
      next: [],
      toggle: everything,
      targets: [`${link}Merged`, `${link}Waiting for merge`],
      tasksHead: ['Background tasks (1)'],
      tasks: [taskRow],
      foot: ['Resumes automatically when all are done'],
    },
  },
  {
    name: 'one settled target on mobile, opened',
    props: { targets: [merged], isMobile: true, defaultExpanded: true },
    expected: {
      ...closed,
      head: ['Merged·Background tasks (1)'],
      next: [link],
      toggle: tasksOnly,
      tasks: [taskRow],
      foot: ['Resuming automatically'],
    },
  },
  {
    name: 'two settled targets on mobile, opened',
    props: {
      targets: [merged, merged],
      isMobile: true,
      defaultExpanded: true,
    },
    expected: {
      head: ['2 of 2 done·Background tasks (1)'],
      next: [],
      toggle: everything,
      targets: [`${link}Merged`, `${link}Merged`],
      tasksHead: ['Background tasks (1)'],
      tasks: [taskRow],
      foot: ['Resuming automatically'],
    },
  },
])('shows background tasks for $name', ({ props, expected }) => {
  render(props)

  expect(snapshot()).toEqual(expected)
})

it.each([
  {
    name: 'only a subagent, one target, opened',
    props: {
      targets: [pending],
      backgroundTasks: [subagent],
      defaultExpanded: true,
    },
    expected: {
      ...closed,
      head: ['Waiting for merge·Resumes automatically·Subagents (1)'],
      next: [link],
      toggle: tasksOnly,
      tasks: [subagentRow],
      below: [],
    },
  },
  {
    name: 'both kinds, one target, closed',
    props: { targets: [pending], backgroundTasks: bothKinds },
    expected: {
      ...closed,
      head: [`Waiting for merge·Resumes automatically·${bothCounts}`],
      next: [link],
      toggle: tasksOnly,
      below: [],
    },
  },
  {
    name: 'both kinds, one target, opened',
    props: {
      targets: [pending],
      backgroundTasks: bothKinds,
      defaultExpanded: true,
    },
    expected: {
      ...closed,
      head: [`Waiting for merge·Resumes automatically·${bothCounts}`],
      next: [link],
      toggle: tasksOnly,
      tasksHead: bothHeads,
      tasks: [taskRow, subagentRow],
      below: [],
    },
  },
  {
    name: 'both kinds, one target on mobile, closed',
    props: { targets: [pending], backgroundTasks: bothKinds, isMobile: true },
    expected: {
      ...closed,
      head: ['Waiting for merge'],
      next: [link],
      toggle: tasksOnly,
      below: [bothCounts],
    },
  },
  {
    name: 'both kinds, two targets on mobile, opened',
    props: {
      targets: [merged, pending],
      backgroundTasks: bothKinds,
      isMobile: true,
      defaultExpanded: true,
    },
    expected: {
      head: ['Waiting·1 of 2 done'],
      next: [],
      toggle: everything,
      targets: [`${link}Merged`, `${link}Waiting for merge`],
      tasksHead: bothHeads,
      tasks: [taskRow, subagentRow],
      foot: ['Resumes automatically when all are done'],
      below: [bothCounts],
    },
  },
])('counts the running work by kind: $name', ({ props, expected }) => {
  render(props)

  const withBelow = () => ({
    ...snapshot(),
    below: texts('.waiting-targets-band-task-count.is-below'),
  })
  expect(withBelow()).toEqual(expected)
})

it('drops the toggle of one target when the last background task ends', () => {
  render({ targets: [pending], defaultExpanded: true })
  render({
    targets: [pending],
    backgroundTasks: [],
    defaultExpanded: true,
  })

  expect(snapshot()).toEqual({
    ...closed,
    head: ['Waiting for merge·Resumes automatically'],
    next: [link],
    toggle: null,
  })
})

it('advances the elapsed time of a listed background task', async () => {
  vi.useFakeTimers()
  vi.setSystemTime(new Date('2026-11-10T00:00:00.000Z'))
  act(() => {
    root.render(
      <BackgroundTaskElapsedStartedAtProvider value={Date.now()}>
        <ConversationStatusBand
          state={{ kind: 'waiting', detail: null, targets: [pending] }}
          elapsedSeconds={0}
          activeTool={undefined}
          backgroundTasks={tasks}
          defaultExpanded
        />
      </BackgroundTaskElapsedStartedAtProvider>,
    )
  })

  await act(async () => {
    await vi.advanceTimersByTimeAsync(1_000)
  })

  expect(snapshot()).toEqual({
    ...closed,
    head: ['Waiting for merge·Resumes automatically·Background tasks (1)'],
    next: [link],
    toggle: tasksOnly,
    tasks: ['Run the sample server · 1m 3s'],
  })
})
