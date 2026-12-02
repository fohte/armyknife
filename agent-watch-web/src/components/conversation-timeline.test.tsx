import { act, createRef } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import type { AsyncAction } from '#async-action-feedback'
import { ConversationTimeline } from '#components/conversation-timeline'

let container: HTMLDivElement
let root: Root | null = null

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

it('renders descendant cards after positioned and trailing async actions', () => {
  const action: AsyncAction = {
    id: 4,
    sessionId: 'parent-session',
    sessionTitle: 'Review the sample change',
    kind: 'merge',
    status: 'mergeFailed',
    pullRequestNumber: 12345,
    timelineIndex: 0,
    error: 'The merge failed.',
    createdAt: Date.parse('2034-03-19T10:20:00.000Z'),
  }
  const scrollRef = createRef<HTMLDivElement>()
  act(() => {
    root?.render(
      <div className="conversation-pane">
        <ConversationTimeline
          actions={[action]}
          hasActiveTool={false}
          hasOlderMessages={false}
          loading={false}
          loadingOlder={false}
          messageCount={0}
          messages={[]}
          onLoadOlder={() => undefined}
          onScroll={() => undefined}
          scrollRef={scrollRef}
          sessionId="parent-session"
          sessionTitle="Review the sample change"
          start={0}
          trailingActions={<div data-testid="trailing-action">Action</div>}
          trailingMessages={[
            <div data-testid="descendant-card" key="child-proposal">
              Child proposal
            </div>,
          ]}
        />
      </div>,
    )
  })

  const timeline = container.querySelector('.conversation-scroll')
  if (timeline === null) throw new Error('Expected the conversation timeline')
  const order = Array.from(timeline.children).map((element) => {
    if (element.matches('.conversation-status')) return 'empty-state'
    if (element.matches('.async-action-item--line')) return 'positioned-action'
    if (element.matches('[data-testid="trailing-action"]'))
      return 'trailing-action'
    if (element.matches('[data-testid="descendant-card"]'))
      return 'descendant-card'
    return 'unexpected'
  })

  expect(order).toEqual([
    'empty-state',
    'positioned-action',
    'trailing-action',
    'descendant-card',
  ])
})
