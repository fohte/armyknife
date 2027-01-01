import '#index.css'
import '#components/command-palette.css'
import '#components/mobile-inbox-layout.css'
import '#components/wait-palette-mobile.css'

import { act, type ReactNode } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, onTestFinished, vi } from 'vitest'
import { page } from 'vitest/browser'

import { CommandPaletteResults } from '#components/command-palette-results'
import { WaitPaletteCandidateGroup } from '#components/wait-palette-candidates'
import { WaitPaletteTaskList } from '#components/wait-palette-task-list'
import type { WaitCandidate } from '#components/wait-palette-types'
import type { Session } from '#types'

const session: Session = {
  id: 'session-imaginary-review',
  workType: 'development',
  engine: 'claude',
  category: 'in_progress',
  isPaused: false,
  kind: null,
  title: 'Review the imaginary system',
  preview: null,
  elapsedSeconds: 1800,
  unread: false,
  task: {
    id: 'task-imaginary-system',
    number: 73,
    title: 'Map an imaginary system',
    priority: 1,
  },
  repo: 'sample-org/paper-boat',
  project: 'paper-boat',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}

const tasklessSession: Session = {
  ...session,
  id: 'session-imaginary-sketch',
  category: 'needs_action',
  kind: 'Plan',
  title: 'Sketch a fictional lighthouse',
  unread: true,
  elapsedSeconds: 7200,
  task: null,
}

const candidates: WaitCandidate[] = [
  {
    id: 'task-imaginary-system',
    kind: 'task',
    number: 73,
    title: 'Map an imaginary system',
  },
  {
    id: 'pr-imaginary-release',
    kind: 'pull-request',
    number: 82,
    title: 'Ship an imaginary release',
  },
  {
    id: session.id,
    kind: 'session',
    title: session.title,
    sessionDetails: session,
  },
  {
    id: tasklessSession.id,
    kind: 'session',
    title: tasklessSession.title,
    disabled: true,
    sessionDetails: tasklessSession,
  },
]

const linkableTask = {
  id: 'task-imaginary-plants',
  number: 64,
  title: 'Water the fictional plants',
  updatedAt: null,
}

const noop = () => undefined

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

function render(children: ReactNode) {
  act(() => {
    root.render(children)
  })
}

// Positions are distances from the row's edges, so rows of every kind compare
// directly.
function rowLayouts() {
  return Array.from(
    container.querySelectorAll('[role="option"], .wait-palette-task-skeleton'),
    (row) => {
      const box = row.getBoundingClientRect()
      const title = row.matches('.wait-palette-task-skeleton')
        ? row.lastElementChild
        : row.querySelector(
            '.session-title, .wait-palette-row-title, .command-palette-item-main',
          )
      const meta = row.querySelector('.session-meta-line')
      const age = row.querySelector('.session-age')?.getBoundingClientRect()
      const check = row
        .querySelector('.session-row-picked, .wait-palette-row-check')
        ?.getBoundingClientRect()
      return {
        titleLeft:
          title === null
            ? null
            : Math.round(title.getBoundingClientRect().left - box.left),
        ageRight: age === undefined ? null : Math.round(box.right - age.right),
        check:
          check === undefined
            ? null
            : {
                right: Math.round(box.right - check.right),
                belowAge: age === undefined ? null : check.top >= age.bottom,
              },
        sessionText:
          title === null || meta === null
            ? null
            : {
                titleColor: getComputedStyle(title).color,
                metaFontSize: getComputedStyle(meta).fontSize,
                metaGap: getComputedStyle(meta).columnGap,
              },
      }
    },
  )
}

const readTitle = 'rgb(212, 212, 216)'
const unreadTitle = 'rgb(250, 250, 250)'

it.each([
  {
    device: 'desktop',
    isMobile: false,
    width: 1280,
    titleLeft: 38,
    metaFontSize: '11.5px',
  },
  {
    device: 'iPhone',
    isMobile: true,
    width: 390,
    titleLeft: 40,
    metaFontSize: '12.5px',
  },
])(
  'lays out wait rows as the design does on $device',
  async ({ isMobile, width, titleLeft, metaFontSize }) => {
    const { innerWidth, innerHeight } = window
    onTestFinished(() => page.viewport(innerWidth, innerHeight))
    await page.viewport(width, 844)

    const taskList = {
      now: new Date(0),
      activeTaskId: null,
      isMobile,
      onLink: noop,
      onCreate: noop,
      onRetry: noop,
    }
    // Nested as in the app, so the shell's mobile styles apply.
    render(
      <div
        className="agent-watch-shell"
        data-layout={isMobile ? 'mobile' : 'desktop'}
      >
        <div
          className="wait-palette-overlay"
          data-mobile={isMobile || undefined}
        >
          <div className="wait-palette">
            <div className="wait-palette-content">
              <WaitPaletteCandidateGroup
                title="RECENT"
                activeCandidateId={null}
                candidates={candidates}
                isMobile={isMobile}
                selectedIds={['pr-imaginary-release', session.id]}
              />
              <WaitPaletteTaskList
                {...taskList}
                list={{ query: '', status: 'ready', tasks: [linkableTask] }}
              />
              <WaitPaletteTaskList
                {...taskList}
                list={{ query: '', status: 'loading' }}
              />
            </div>
          </div>
        </div>
      </div>,
    )

    const titleOnly = {
      titleLeft,
      ageRight: null,
      check: null,
      sessionText: null,
    }
    const sessionRow = (titleColor: string) => ({
      titleLeft,
      ageRight: 16,
      sessionText: { titleColor, metaFontSize, metaGap: '6px' },
    })
    expect(rowLayouts()).toEqual([
      titleOnly,
      { ...titleOnly, check: { right: 16, belowAge: null } },
      { ...sessionRow(readTitle), check: { right: 16, belowAge: true } },
      { ...sessionRow(unreadTitle), check: null },
      titleOnly,
      titleOnly,
      titleOnly,
      titleOnly,
      titleOnly,
    ])
  },
)

it('aligns titles and times across command palette rows', () => {
  render(
    <div className="command-palette">
      <CommandPaletteResults
        groups={[
          {
            heading: 'SESSIONS',
            items: [{ type: 'session', id: session.id, session }],
          },
          {
            heading: 'TQ TASKS',
            items: [
              {
                type: 'task',
                id: 'task:plants',
                task: { ...linkableTask, priority: 2 },
                sessions: [],
              },
            ],
          },
          {
            heading: 'COMMANDS',
            items: [
              {
                type: 'command',
                id: 'new-session',
                label: 'New session',
                description: 'Start Claude Code or Codex in a directory',
              },
            ],
          },
        ]}
        onHover={noop}
        onSelect={noop}
      />
    </div>,
  )

  const titleOnly = {
    titleLeft: 38,
    ageRight: null,
    check: null,
    sessionText: null,
  }
  expect(rowLayouts()).toEqual([
    {
      titleLeft: 38,
      ageRight: 16,
      check: null,
      sessionText: {
        titleColor: readTitle,
        metaFontSize: '11.5px',
        metaGap: '6px',
      },
    },
    titleOnly,
    titleOnly,
  ])
})
