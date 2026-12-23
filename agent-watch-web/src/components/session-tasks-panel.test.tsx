import '#index.css'

import { act, type ComponentProps, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { SessionTasksPanel } from '#components/session-tasks-panel'
import type { SessionTask } from '#types'

const openTask: SessionTask = {
  id: 'example-open-task',
  number: 2048,
  title: 'Improve request reliability',
  priority: 1,
}

function completedTasks(count: number): SessionTask[] {
  return Array.from({ length: count }, (_, index) => ({
    id: `example-completed-task-${String(index + 1)}`,
    number: 2047 - index,
    title: `Document request behavior ${String(index + 1)}`,
    priority: null,
    isClosed: true,
  }))
}

const openTitle = 'tq-2048 Improve request reliability'
const completedTitle = (index: number) =>
  `tq-${String(2048 - index)} Document request behavior ${String(index)}`

let container: HTMLDivElement
let root: Root | null = null

function Harness(
  props: Omit<
    ComponentProps<typeof SessionTasksPanel>,
    'completedOpen' | 'onOpenCompleted'
  >,
) {
  const [completedOpen, setCompletedOpen] = useState(false)
  return (
    <SessionTasksPanel
      {...props}
      completedOpen={completedOpen}
      onOpenCompleted={() => {
        setCompletedOpen(true)
      }}
    />
  )
}

function render(
  tasks: readonly SessionTask[],
  onMakePrimary?: (taskId: string) => Promise<boolean>,
) {
  act(() => {
    root?.render(
      <Harness
        tasks={tasks}
        primaryTaskId={openTask.id}
        {...(onMakePrimary === undefined ? {} : { onMakePrimary })}
      />,
    )
  })
}

function toggle() {
  return container.querySelector<HTMLButtonElement>(
    '.session-tasks-panel-completed-toggle',
  )
}

function pressToggle() {
  act(() => {
    toggle()?.click()
  })
}

function state() {
  const links = Array.from(container.querySelectorAll('a'))
  return {
    titles: links.map((link) => link.textContent),
    toggle: toggle()?.textContent ?? null,
    focused:
      links.find((link) => link === document.activeElement)?.textContent ??
      null,
  }
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.unstubAllGlobals()
})

it('reveals completed tasks four at first, then all, and focuses the first new one', () => {
  render([...completedTasks(5), openTask])
  const collapsed = state()
  pressToggle()
  const firstFour = state()
  pressToggle()
  const all = state()

  const fourTitles = [openTitle, ...[1, 2, 3, 4].map(completedTitle)]
  const snapshot = () => ({ collapsed, firstFour, all })
  expect(snapshot()).toEqual({
    collapsed: {
      titles: [openTitle],
      toggle: '5 completed ›',
      focused: null,
    },
    firstFour: { titles: fourTitles, toggle: 'Show 1 more', focused: null },
    all: {
      titles: [...fourTitles, completedTitle(5)],
      toggle: null,
      focused: completedTitle(5),
    },
  })
})

it('focuses the first completed task when one press shows them all', () => {
  render([openTask, ...completedTasks(2)])
  pressToggle()

  expect(state()).toEqual({
    titles: [openTitle, completedTitle(1), completedTitle(2)],
    toggle: null,
    focused: completedTitle(1),
  })
})

it('offers to make every other task primary', async () => {
  const onMakePrimary = vi.fn(() => Promise.resolve(true))
  render([openTask, ...completedTasks(1)], onMakePrimary)
  pressToggle()

  const controls = Array.from(
    container.querySelectorAll('li'),
    (row) =>
      row.querySelector('button')?.getAttribute('aria-label') ??
      row.querySelector('.session-info-row-meta')?.textContent,
  )
  await act(async () => {
    container
      .querySelector<HTMLButtonElement>('[aria-label="Make tq-2047 primary"]')
      ?.click()
    await Promise.resolve()
  })

  const snapshot = () => ({ controls, calls: onMakePrimary.mock.calls })
  expect(snapshot()).toEqual({
    controls: ['Primary', 'Make tq-2047 primary'],
    calls: [['example-completed-task-1']],
  })
})
