import '#index.css'
import '#components/inbox-filter.css'

import { act, type ReactElement } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, onTestFinished, vi } from 'vitest'
import { page, userEvent } from 'vitest/browser'

import { ConversationPaneView } from '#components/conversation-pane-view'
import type { ConversationPaneViewProps } from '#components/conversation-pane-view-props'
import { InboxFilterDialog } from '#components/inbox-filter-dialog'
import {
  sampleTodo,
  sessionWaitingForCritReview,
} from '#components/pending-cards-fixtures.test'
import { ResizableColumns } from '#components/resizable-columns'
import type { Session } from '#types'

let container: HTMLDivElement
let root: Root

// Drafts stay in memory past a test, keyed by the session.
let session: Session
let sessionCount = 0

beforeEach(() => {
  sessionCount += 1
  session = sessionWaitingForCritReview(
    `layers-session-${String(sessionCount)}`,
    {
      category: 'in_progress',
      // Skills are offered only for a known engine.
      engine: 'claude',
      ancestorSessionIds: [],
      isWaitingForCritReview: false,
      pullRequest: {
        number: 42,
        state: 'Open',
        owner: 'example-org',
        repo: 'example-service',
        title: 'Update the sample service',
        headSha: 'fixture-head',
        ciState: 'Successful',
        isCurrentBranch: true,
      },
    },
  )
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  vi.stubGlobal(
    'fetch',
    vi.fn(() => Promise.resolve(new Response('{}'))),
  )
  // Narrow and short enough to stay inside the viewport of the browser, outside
  // of which no element is found at a point.
  container = document.createElement('div')
  container.style.cssText =
    'display:flex;flex-direction:column;width:390px;height:600px'
  document.body.append(container)
})

afterEach(() => {
  act(() => {
    root.unmount()
  })
  container.remove()
  window.localStorage.clear()
  vi.unstubAllGlobals()
})

async function nextFrames() {
  await act(async () => {
    await new Promise((resolve) => {
      window.requestAnimationFrame(() => window.requestAnimationFrame(resolve))
    })
  })
}

async function render(
  overrides: Partial<ConversationPaneViewProps>,
  wrap: (pane: ReactElement) => ReactElement = (pane) => pane,
) {
  root = createRoot(container)
  act(() => {
    root.render(
      wrap(
        <ConversationPaneView
          session={session}
          sessions={[session]}
          messages={[{ type: 'assistant', text: 'Sample message' }]}
          pendingDescendantCards={[sampleTodo(session, 1)]}
          actions={{
            message: true,
            answerQuestion: true,
            permission: { approve: true, reject: true },
            interrupt: true,
            openInTerminal: true,
            rewind: false,
          }}
          loading={false}
          error={null}
          onAction={() => Promise.resolve(true)}
          onSelectSession={() => undefined}
          {...overrides}
        />,
      ),
    )
  })
  await nextFrames()
}

function find(selector: string): HTMLElement {
  const element = document.querySelector<HTMLElement>(selector)
  if (element === null) throw new Error(`Missing element: ${selector}`)
  return element
}

// What is painted in front where the list and the row overlap.
function inFront(list: string, row: string) {
  const a = find(list).getBoundingClientRect()
  const b = find(row).getBoundingClientRect()
  const left = Math.max(a.left, b.left)
  const right = Math.min(a.right, b.right)
  const top = Math.max(a.top, b.top)
  const bottom = Math.min(a.bottom, b.bottom)
  if (left >= right || top >= bottom) return 'no overlap'
  const front = document.elementFromPoint(
    (left + right) / 2,
    (top + bottom) / 2,
  )
  return find(list).contains(front) ? 'list' : 'row'
}

it('shows the skill list in front of the rows above the reply', async () => {
  await render({
    skills: Array.from({ length: 8 }, (_, index) => ({
      name: `sample-${String(index + 1)}`,
      description: 'A sample skill',
    })),
  })
  await act(async () => {
    await userEvent.type(find('textarea[aria-label="Message"]'), '/')
  })
  await nextFrames()

  const list = '.composer-skill-suggestions'
  const actual = () => ({
    pendingLine: inFront(list, '.pending-cards-line'),
    mergeBand: inFront(list, '.merge-band'),
  })
  expect(actual()).toEqual({ pendingLine: 'list', mergeBand: 'list' })
})

it('shows the background task list in front of the pending line', async () => {
  // Only a band that waits for you lists the tasks in a disclosure.
  session = { ...session, category: 'needs_action', kind: 'Question' }
  await render({
    backgroundTasks: [1, 2].map((index) => ({
      id: `sample-task-${String(index)}`,
      description: `Sample task ${String(index)}`,
      elapsedSeconds: 60,
      kind: 'background_task',
    })),
  })
  await act(async () => {
    await userEvent.click(find('.conversation-status-band-tasks summary'))
  })
  await nextFrames()

  expect(
    inFront('.conversation-status-band-tasks ul', '.pending-cards-line'),
  ).toBe('list')
})

// Wide enough for a pinned column and for two panes side by side.
async function useDesktopViewport() {
  const { innerWidth, innerHeight } = window
  onTestFinished(() => page.viewport(innerWidth, innerHeight))
  await page.viewport(1280, 800)
  container.style.width = '1280px'
}

it('shows the header menu in front of the pinned session info', async () => {
  await useDesktopViewport()
  window.localStorage.setItem('agent-watch:session-info-pinned', 'true')
  await render({ onClose: () => undefined })
  await act(async () => {
    await userEvent.click(find('.conversation-more'))
  })
  await nextFrames()
  // Long enough to reach over the column, however tall the header is.
  find('.conversation-actions-menu').style.minHeight = '300px'
  await nextFrames()

  expect(
    inFront('.conversation-actions-menu', '.session-info-column[data-docked]'),
  ).toBe('list')
})

it('shows the work type details in front of the pending line', async () => {
  await render({
    workTypeStatus: {
      session_id: session.id,
      engine: 'claude',
      work_type: 'sample-role',
      pinned: true,
      persistent: true,
      current_skill_path: null,
      current_skill_version: null,
      version_in_context: null,
      context_skill_name: null,
      injected_at: null,
      delivery_next_part: null,
      delivery_parts: null,
      error: null,
      status: 'applied',
    },
  })
  await act(async () => {
    await userEvent.click(find('.persistent-work-type-trigger'))
  })
  await nextFrames()
  // Tall enough to reach up over the pending line.
  find('.persistent-work-type-card').style.minHeight = '400px'
  await nextFrames()

  expect(inFront('.persistent-work-type-card', '.pending-cards')).toBe('list')
})

it('shows the Inbox filter in front of the pending cards beside it', async () => {
  await useDesktopViewport()
  await render(
    {
      pendingDescendantCards: [
        sampleTodo(session, 1, { detail: 'Sample detail\n\n'.repeat(60) }),
      ],
    },
    (pane) => (
      <ResizableColumns
        // The overlay is placed against the columns, so this box, like the
        // Inbox view, is not positioned.
        first={
          <div>
            <InboxFilterDialog
              mobile={false}
              sessions={[session]}
              query=""
              onQueryChange={() => undefined}
              onApply={() => undefined}
              onClose={() => undefined}
            />
          </div>
        }
        second={pane}
        storageKey={null}
        firstSize={300}
        firstMinSize={200}
        secondMinSize={300}
        label="Resize session list and conversation"
      />
    ),
  )
  // Open, the cards cover the conversation up to where the filter is.
  act(() => {
    find('.pending-cards-line').click()
  })
  await nextFrames()

  expect(inFront('.inbox-filter-dialog', '.pending-cards')).toBe('list')
})
