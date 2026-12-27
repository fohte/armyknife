import '#index.css'

import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { LaterMenu } from '#components/later-menu'
import type { Session } from '#types'

const session: Session = {
  id: 'sample-session',
  category: 'needs_action',
  isPaused: false,
  kind: 'Question',
  title: 'Pick a sample name',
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
      <LaterMenu
        isMobile
        session={shown}
        laterTimes={null}
        laterTimesError={false}
        isSubmitting={false}
        onSelect={() => undefined}
        onBackNow={() => undefined}
        onClose={() => undefined}
      />,
    )
  })
}

function find(selector: string) {
  const found = container.querySelector<HTMLElement>(selector)
  if (found === null) throw new Error(`Element not found: ${selector}`)
  return found
}

const style = (selector: string) => getComputedStyle(find(selector))

const square = '0px'
const round = '50%'
const yellow = 'rgb(251, 191, 36)'
const gray = 'rgb(161, 161, 170)'

it.each<{
  name: string
  change: Partial<Session>
  state: string
  color: string
  radius: string
}>([
  {
    name: 'a session that needs an answer',
    change: {},
    state: 'Question',
    color: yellow,
    radius: square,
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
    radius: round,
  },
  {
    name: 'a waiting session',
    change: { category: 'waiting', kind: null },
    state: 'Waiting',
    color: gray,
    radius: round,
  },
  {
    name: 'a Later session',
    change: { category: 'later', kind: null },
    state: 'Later',
    color: gray,
    radius: round,
  },
  {
    name: 'a Later session whose last run failed',
    change: { category: 'later', kind: 'Error' },
    state: 'Later',
    color: gray,
    radius: round,
  },
  {
    name: 'a Later session with a to-do kind',
    change: { category: 'later', kind: 'Todo' },
    state: 'Later',
    color: gray,
    radius: round,
  },
  {
    name: 'a failed session',
    change: { kind: 'Error' },
    state: 'Error',
    color: 'rgb(248, 113, 113)',
    radius: square,
  },
  {
    name: 'a session with a todo',
    change: { kind: 'Todo' },
    state: 'To-do',
    color: yellow,
    radius: square,
  },
  {
    name: 'a stopped session',
    change: { kind: 'Stopped' },
    state: 'Stopped',
    color: yellow,
    radius: square,
  },
])(
  'shows the state of $name before its title',
  ({ change, state, color, radius }) => {
    render({ ...session, ...change })

    const line = () => ({
      text: Array.from(
        find('.later-menu-mobile-session').children,
        (child) => child.textContent,
      ),
      mark: {
        width: style('.session-row-status-mark').width,
        radius: style('.session-row-status-mark').borderRadius,
        color: style('.session-row-status-mark').backgroundColor,
      },
      stateColor: style('.session-row-status > span:last-child').color,
    })
    expect(line()).toEqual({
      text: [state, session.title],
      mark: { width: '7px', radius, color },
      stateColor: color,
    })
  },
)

it('shows the Done check and muted status label', () => {
  render({ ...session, category: 'done', kind: null })

  const check = find('.session-row-status-check')
  const label = find('.session-row-status > span:last-child')
  const snapshot = () => ({
    check: check.textContent,
    checkColor: getComputedStyle(check).color,
    label: label.textContent,
    labelColor: getComputedStyle(label).color,
  })
  expect(snapshot()).toEqual({
    check: '✓',
    checkColor: 'rgb(113, 113, 122)',
    label: 'Done',
    labelColor: 'rgb(161, 161, 170)',
  })
})

it('spaces and colors the line as designed', () => {
  render(session)

  const line = () => ({
    padding: style('.later-menu-mobile-session').padding,
    gap: style('.later-menu-mobile-session').gap,
    fontSize: style('.later-menu-mobile-session').fontSize,
    titleColor: style('.later-menu-mobile-session-title').color,
  })
  expect(line()).toEqual({
    padding: '4px 16px 10px',
    gap: '8px',
    fontSize: '13px',
    titleColor: 'rgb(212, 212, 216)',
  })
})

it('keeps one line and cuts off only a long title', () => {
  render({ ...session, title: 'A very long imaginary title '.repeat(8) })

  const line = () => {
    const row = find('.later-menu-mobile-session')
    const status = find('.session-row-status')
    const title = find('.later-menu-mobile-session-title')
    const middle = (element: HTMLElement) => {
      const { top, height } = element.getBoundingClientRect()
      return top + height / 2
    }
    return {
      titleOverflow: style('.later-menu-mobile-session-title').textOverflow,
      titleCut: title.scrollWidth > title.clientWidth,
      stateCut: status.scrollWidth > status.clientWidth,
      overflowsSheet: row.scrollWidth > row.clientWidth,
      sameLine: Math.abs(middle(status) - middle(title)) < 2,
    }
  }
  expect(line()).toEqual({
    titleOverflow: 'ellipsis',
    titleCut: true,
    stateCut: false,
    overflowsSheet: false,
    sameLine: true,
  })
})
