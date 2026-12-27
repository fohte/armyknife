import '#index.css'

import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { SessionRowActionsSheet } from '#components/session-row-actions-sheet'
import type { Session } from '#types'

const session: Session = {
  id: 'sample-session',
  category: 'needs_action',
  isPaused: false,
  kind: 'Review',
  title: 'Review the sample service changes',
  preview: null,
  elapsedSeconds: 120,
  unread: false,
  task: null,
  repo: 'example/service',
  project: 'service',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}

let container: HTMLDivElement
let root: Root

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  // The shell sets the size of every button inside it.
  container = document.createElement('div')
  container.className = 'agent-watch-shell'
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

function render(shown: Session) {
  act(() => {
    root.render(
      <SessionRowActionsSheet
        session={shown}
        onCloseSession={() => undefined}
        onCancel={() => undefined}
      />,
    )
  })
}

function style(selector: string) {
  const found = container.querySelector(selector)
  if (found === null) throw new Error(`Element not found: ${selector}`)
  return getComputedStyle(found)
}

const square = '0px'
const yellow = 'rgb(251, 191, 36)'

it.each<{
  name: string
  change: Partial<Session>
  state: string
  color: string
  radius: string
  close: string
}>([
  {
    name: 'a session waiting for a review',
    change: {},
    state: 'Review',
    color: yellow,
    radius: square,
    close: 'Close session…',
  },
  {
    name: 'a session waiting on a to-do',
    change: { kind: 'Todo' },
    state: 'To-do',
    color: yellow,
    radius: square,
    close: 'Close session…',
  },
  {
    name: 'a stopped session',
    change: { kind: 'Stopped' },
    state: 'Stopped',
    color: yellow,
    radius: square,
    close: 'Close session…',
  },
  {
    name: 'a failed session',
    change: { kind: 'Error' },
    state: 'Error',
    color: 'rgb(248, 113, 113)',
    radius: square,
    close: 'Close session…',
  },
  {
    name: 'a working session',
    change: {
      category: 'in_progress',
      activityStatus: 'working',
      kind: null,
    },
    state: 'Working',
    color: 'rgb(96, 165, 250)',
    radius: '50%',
    close: 'Close session…',
  },
  {
    name: 'a Later session',
    change: { category: 'later', kind: null },
    state: 'Later',
    color: 'rgb(161, 161, 170)',
    radius: '50%',
    close: 'Close session…',
  },
])(
  'heads the sheet with the state of $name',
  ({ change, state, color, radius, close }) => {
    render({ ...session, ...change })

    const sheet = () => ({
      mark: {
        width: style('.session-row-status-mark').width,
        radius: style('.session-row-status-mark').borderRadius,
        color: style('.session-row-status-mark').backgroundColor,
      },
      state: {
        text: container.querySelector('.session-row-status')?.textContent,
        color: style('.session-row-status > span:last-child').color,
      },
      close: container.querySelector('[role="menuitem"]')?.textContent,
    })
    expect(sheet()).toEqual({
      mark: { width: '7px', radius, color },
      state: { text: state, color },
      close,
    })
  },
)

it('uses the Done check and its separate muted label color', () => {
  render({ ...session, category: 'done', kind: null })

  const check = container.querySelector('.session-row-status-check')
  const label = container.querySelector('.session-row-status > span:last-child')
  const snapshot = () => ({
    check: check?.textContent,
    checkColor: check === null ? null : getComputedStyle(check).color,
    label: label?.textContent,
    labelColor: label === null ? null : getComputedStyle(label).color,
  })
  expect(snapshot()).toEqual({
    check: '✓',
    checkColor: 'rgb(113, 113, 122)',
    label: 'Done',
    labelColor: 'rgb(161, 161, 170)',
  })
})

it('keeps its button sizes inside the shell and clears the bottom edge', () => {
  render(session)

  const sizes = () => ({
    close: style('[role="menuitem"]').fontSize,
    cancel: style('.session-row-actions-cancel > button').fontSize,
    paddingBottom: style('.session-row-actions-sheet').paddingBottom,
  })
  expect(sizes()).toEqual({
    close: '15px',
    cancel: '13px',
    paddingBottom: '30px',
  })
})
