import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { useSessionViewLayout } from '#use-session-view-layout'

function LayoutHarness({
  selectedSessionId,
  statusPanelOpen,
}: {
  selectedSessionId: string | null
  statusPanelOpen: boolean
}) {
  const layout = useSessionViewLayout({ selectedSessionId, statusPanelOpen })

  return (
    <>
      <button
        type="button"
        onClick={() => {
          layout.setActiveSessionView({
            sessionId: 'fixture-session',
            tabId: 'review-document',
          })
        }}
      >
        Open drafts
      </button>
      <button type="button" onClick={layout.toggleInbox}>
        Toggle Inbox
      </button>
      <output>{layout.inboxCollapsed ? 'collapsed' : 'expanded'}</output>
    </>
  )
}

let container: HTMLDivElement
let root: Root | null = null

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
})

afterEach(() => {
  if (root !== null) {
    act(() => {
      root?.unmount()
    })
  }
  root = null
  container.remove()
  vi.unstubAllGlobals()
})

function renderLayout(
  selectedSessionId = 'fixture-session',
  statusPanelOpen = false,
) {
  act(() => {
    root?.render(
      <LayoutHarness
        selectedSessionId={selectedSessionId}
        statusPanelOpen={statusPanelOpen}
      />,
    )
  })
}

function click(label: string) {
  const button = [...container.querySelectorAll('button')].find(
    (candidate) => candidate.textContent === label,
  )
  act(() => {
    button?.click()
  })
}

function inboxState() {
  return container.querySelector('output')?.textContent
}

it('collapses Inbox for another session view and restores it for a different session', () => {
  renderLayout()
  click('Open drafts')
  expect(inboxState()).toBe('collapsed')

  renderLayout('another-fixture-session')
  expect(inboxState()).toBe('expanded')
})

it('keeps the manual Inbox toggle ahead of the automatic state', () => {
  renderLayout('fixture-session', true)
  expect(inboxState()).toBe('collapsed')

  click('Toggle Inbox')
  expect(inboxState()).toBe('expanded')
  renderLayout('fixture-session', false)
  expect(inboxState()).toBe('expanded')

  click('Toggle Inbox')
  expect(inboxState()).toBe('collapsed')
})
