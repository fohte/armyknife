import { act, useState } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { DesktopConversationActionsMenu } from '#components/desktop-conversation-actions-menu'
import { MobileConversationActionsMenu } from '#components/mobile-conversation-actions-menu'
import type { WorkTypeOption } from '#work-type-api'

let container: HTMLDivElement
let root: Root | undefined
const options: WorkTypeOption[] = [
  { name: 'sample-role', persistent: true },
  { name: 'sample-review', persistent: false },
]

function hasText(element: Element, text: string) {
  return element.textContent.includes(text)
}

function requireButton(label: string) {
  const button = Array.from(document.querySelectorAll('button')).find(
    (candidate) =>
      candidate.getAttribute('aria-label') === label ||
      hasText(candidate, label),
  )
  if (button === undefined) throw new Error(`Expected ${label} button`)
  return button
}

function requireItem(selector: string, label: string) {
  const item = Array.from(document.querySelectorAll(selector)).find(
    (candidate) => hasText(candidate, label),
  )
  if (item === undefined) throw new Error(`Expected ${label} item`)
  return item
}

function renderDesktop(
  onSelectWorkType: (workType: string | null) => void,
  openWorkTypeMenu = false,
) {
  const nextRoot = createRoot(container)
  root = nextRoot
  act(() => {
    nextRoot.render(
      <DesktopConversationActionsMenu
        {...(openWorkTypeMenu ? { open: true, workTypeMenuOpen: true } : {})}
        workTypes={options}
        repository="example-org/example-repo"
        currentWorkType="sample-role"
        onSelectWorkType={onSelectWorkType}
      />,
    )
  })
}

function renderMobile(onSelectWorkType: (workType: string | null) => void) {
  const nextRoot = createRoot(container)
  root = nextRoot
  function MobileMenuHarness() {
    const [workTypeSelectorOpen, setWorkTypeSelectorOpen] = useState(false)
    return (
      <MobileConversationActionsMenu
        sessionId="sample-session"
        isDone={false}
        isStarred={false}
        onEditTitle={() => undefined}
        workTypes={options}
        repository="example-org/example-repo"
        currentWorkType="sample-role"
        workTypeSelectorOpen={workTypeSelectorOpen}
        onWorkTypeSelectorOpenChange={setWorkTypeSelectorOpen}
        onSelectWorkType={onSelectWorkType}
      />
    )
  }
  act(() => {
    nextRoot.render(<MobileMenuHarness />)
  })
}

function workTypeCardHeadings() {
  return Array.from(
    document.querySelectorAll('.persistent-work-type-card-title'),
  ).map((heading) => heading.textContent)
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
})

afterEach(() => {
  act(() => root?.unmount())
  root = undefined
  container.remove()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

it('selects a work type from the desktop submenu', async () => {
  const onSelectWorkType = vi.fn()
  renderDesktop(onSelectWorkType)

  await act(async () => {
    await userEvent.click(requireButton('More session actions'))
  })
  await act(async () => {
    await userEvent.hover(
      requireItem('.conversation-actions-menu-item', 'Work type'),
    )
    await vi.waitFor(() =>
      requireItem('.conversation-actions-menu-item', 'sample-review'),
    )
  })
  await act(async () => {
    await userEvent.click(
      requireItem('.conversation-actions-menu-item', 'sample-review'),
    )
  })

  expect(onSelectWorkType.mock.calls).toEqual([['sample-review']])
})

it('shows the Work type heading in the desktop submenu', () => {
  renderDesktop(vi.fn(), true)

  expect(workTypeCardHeadings()).toEqual(['Work type'])
})

it('shows the Work type heading in the mobile selector sheet', async () => {
  renderMobile(vi.fn())

  await act(async () => {
    await userEvent.click(requireButton('More actions'))
  })
  await act(async () => {
    await userEvent.click(
      requireItem('.mobile-conversation-actions-menu-item', 'Work type'),
    )
  })

  expect(workTypeCardHeadings()).toEqual(['Work type'])
})

it('clears the current work type from the mobile selector sheet', async () => {
  const onSelectWorkType = vi.fn()
  renderMobile(onSelectWorkType)

  await act(async () => {
    await userEvent.click(requireButton('More actions'))
  })
  await act(async () => {
    await userEvent.click(
      requireItem('.mobile-conversation-actions-menu-item', 'Work type'),
    )
  })
  await act(async () => {
    await userEvent.click(requireButton('Clear role'))
  })

  expect(onSelectWorkType.mock.calls).toEqual([[null]])
})
