import '#index.css'

import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { InboxItemMergeView } from '#components/inbox-item-merge-view'
import { InboxItemPaneView } from '#components/inbox-item-pane-view'
import type { InboxItem } from '#inbox-items'
import type { PullRequest } from '#types'

const noop = () => undefined

const pullRequest: PullRequest = {
  number: 12,
  state: 'Open',
  owner: 'example',
  repo: 'service',
  headSha: 'sample-head',
  ciState: 'Successful',
}

const item: InboxItem = {
  key: 'sample-item',
  session: {
    id: 'sample-session',
    category: 'needs_action',
    isPaused: false,
    kind: null,
    title: 'Sample session',
    preview: null,
    elapsedSeconds: 8,
    unread: false,
    task: null,
    repo: 'example/service',
    project: 'sample project',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
  },
  waiting: {
    kind: 'Merge',
    since: '2020-01-01T00:00:00.000Z',
    title: 'PR #12 Limit the retries',
  },
  pullRequest,
}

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

function style(selector: string) {
  const element = container.querySelector(selector)
  if (element === null) throw new Error(`Element not found: ${selector}`)
  const { fontSize, fontWeight } = getComputedStyle(element)
  return {
    fontSize,
    fontWeight,
    height: element.getBoundingClientRect().height,
  }
}

it.each([
  { name: 'beside the list', onBack: undefined, height: 28 },
  { name: 'on a phone', onBack: noop, height: 44 },
])('sizes what a Merge item offers as designed $name', ({ onBack, height }) => {
  act(() => {
    root.render(
      <div className="agent-watch-shell">
        <InboxItemPaneView
          item={item}
          onBack={onBack}
          position={null}
          onOpenConversation={noop}
          onOpenReview={noop}
          content={{ card: null, latestReply: null }}
          merge={
            <InboxItemMergeView
              pullRequest={pullRequest}
              isMobile={onBack !== undefined}
              onMerge={noop}
              onRetry={noop}
            />
          }
          cardProps={{
            actions: {
              message: true,
              answerQuestion: true,
              interrupt: false,
              openInTerminal: false,
              rewind: false,
            },
            actionsReady: true,
            openInTerminalStatus: null,
            onAction: () => Promise.resolve(true),
            onOpenInTerminal: noop,
            onSelectSession: noop,
          }}
          footer={null}
        />
      </div>,
    )
  })

  const styles = () => ({
    merge: style('.inbox-item-merge button'),
    openPullRequest: style('a.inbox-item-pane-link'),
    openConversation: style('button.inbox-item-pane-link'),
  })
  const link = { fontSize: '13px', fontWeight: '400', height }
  expect(styles()).toEqual({
    merge: { fontSize: '12px', fontWeight: '700', height },
    openPullRequest: link,
    openConversation: link,
  })
})
