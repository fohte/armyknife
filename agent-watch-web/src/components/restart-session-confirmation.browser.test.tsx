import '#index.css'

import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { RestartSessionConfirmation } from '#components/restart-session-confirmation'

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

it.each([
  {
    name: 'a session waiting on a to-do',
    category: 'needs_action' as const,
    kind: 'Todo' as const,
    label: 'To-do',
    markColor: 'rgb(251, 191, 36)',
    markRadius: '0px',
  },
  {
    name: 'a stopped session',
    category: 'needs_action' as const,
    kind: 'Stopped' as const,
    label: 'Stopped',
    markColor: 'rgb(251, 191, 36)',
    markRadius: '0px',
  },
  {
    name: 'a working session',
    category: 'in_progress' as const,
    kind: null,
    label: 'Working',
    markColor: 'rgb(96, 165, 250)',
    markRadius: '50%',
  },
  {
    name: 'a waiting session',
    category: 'waiting' as const,
    kind: null,
    label: 'Waiting',
    markColor: 'rgb(161, 161, 170)',
    markRadius: '50%',
  },
  {
    name: 'an error session',
    category: 'needs_action' as const,
    kind: 'Error' as const,
    label: 'Error',
    markColor: 'rgb(248, 113, 113)',
    markRadius: '0px',
  },
  {
    name: 'a Later session with a failed kind',
    category: 'later' as const,
    kind: 'Error' as const,
    label: 'Later',
    markColor: 'rgb(161, 161, 170)',
    markRadius: '50%',
  },
])(
  'shows $label under the heading for $name',
  ({ category, kind, label, markColor, markRadius }) => {
    act(() => {
      root.render(
        <RestartSessionConfirmation
          session={{ category, kind, title: 'Sample session' }}
          onCancel={() => undefined}
          onConfirm={() => undefined}
        />,
      )
    })

    const status = document.querySelector<HTMLElement>(
      '.restart-session-confirmation-session .session-row-status',
    )
    const mark = document.querySelector<HTMLElement>(
      '.restart-session-confirmation-session .session-row-status-mark',
    )
    const order = [
      ...document.querySelectorAll(
        '.restart-session-confirmation > :is(h2, p, .restart-session-confirmation-session)',
      ),
    ]
      .sort(
        (a, b) => a.getBoundingClientRect().top - b.getBoundingClientRect().top,
      )
      .map((element) => element.className)
    const snapshot = () => ({
      status: status?.textContent,
      markColor: mark === null ? null : getComputedStyle(mark).backgroundColor,
      markRadius: mark === null ? null : getComputedStyle(mark).borderRadius,
      order,
    })
    expect(snapshot()).toEqual({
      status: label,
      markColor,
      markRadius,
      order: ['', 'restart-session-confirmation-session', ''],
    })
  },
)
