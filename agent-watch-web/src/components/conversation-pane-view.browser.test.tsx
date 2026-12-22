import '#index.css'

import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { sessionWaitingForCritReview } from '#components/child-crit-reviews-fixtures.test'
import { ConversationPaneView } from '#components/conversation-pane-view'
import type { SessionActions } from '#types'

let container: HTMLDivElement
let root: Root | null = null

const parent = sessionWaitingForCritReview('fixture-parent', {
  ancestorSessionIds: [],
  isWaitingForCritReview: false,
})
const child = sessionWaitingForCritReview('fixture-child')
const actions: SessionActions = {
  message: true,
  answerQuestion: true,
  permission: { approve: true, reject: true },
  interrupt: true,
  openInTerminal: true,
  rewind: false,
}

const landmarks = [
  ['.conversation-header', 'header'],
  ['.conversation-restart-pending', 'restart banner'],
  ['.conversation-ended:not(.conversation-restart-pending)', 'ended banner'],
  ['.stuck-session-band', 'stuck band'],
  ['.child-crit-reviews', 'child reviews'],
  ['.conversation-composer', 'composer'],
] as const

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  vi.stubGlobal(
    'fetch',
    vi.fn(() => Promise.resolve(new Response('{}'))),
  )
  container = document.createElement('div')
  document.body.append(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.unstubAllGlobals()
})

it.each([
  {
    name: 'above the composer',
    restartWhenIdle: false,
    overrides: {},
    expected: ['header', 'child reviews', 'composer'],
  },
  {
    name: 'below the restart banner',
    restartWhenIdle: true,
    overrides: {},
    expected: ['header', 'restart banner', 'child reviews'],
  },
  {
    name: 'nowhere in an ended conversation',
    restartWhenIdle: false,
    overrides: { message: false },
    expected: ['header', 'ended banner'],
  },
  {
    name: 'nowhere while the session is stuck',
    restartWhenIdle: false,
    overrides: { startup: 'stuck' as const },
    expected: ['header', 'stuck band'],
  },
])(
  'puts the child review line $name',
  ({ restartWhenIdle, overrides, expected }) => {
    root = createRoot(container)
    act(() => {
      root?.render(
        <ConversationPaneView
          session={{ ...parent, restartWhenIdle }}
          sessions={[parent, child]}
          messages={[]}
          actions={{ ...actions, ...overrides }}
          loading={false}
          error={null}
          onAction={() => Promise.resolve(true)}
          onSelectSession={() => undefined}
        />,
      )
    })

    const rendered = Array.from(
      container.querySelectorAll(
        landmarks.map(([selector]) => selector).join(', '),
      ),
      (element) =>
        landmarks.find(([selector]) => element.matches(selector))?.[1],
    )
    expect(rendered).toEqual(expected)
  },
)
