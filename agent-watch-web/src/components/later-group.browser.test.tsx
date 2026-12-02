import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { LaterGroup } from '#components/later-group'

let container: HTMLDivElement
let root: Root | null = null

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

it('requests a fold when the group toggle is clicked', async () => {
  const onToggle = vi.fn()
  root = createRoot(container)
  act(() => {
    root?.render(
      <LaterGroup
        items={[
          {
            id: 'https://example.test/fixture-org/repo/pull/731',
            kind: 'pr',
            href: 'https://example.test/repo/pull/731',
            reference: 'PR #731',
            title: 'Improve upload retries',
            state: 'Waiting',
            status: 'waiting',
          },
        ]}
        sessionCount="1 session"
        open
        onToggle={onToggle}
      >
        <li>Review the retry policy</li>
      </LaterGroup>,
    )
  })
  const toggle = container.querySelector<HTMLButtonElement>(
    '.later-group-toggle',
  )
  if (toggle === null) throw new Error('The group toggle is missing')

  await act(async () => {
    await userEvent.click(toggle)
  })

  const snapshot = () => ({
    callbackCalls: onToggle.mock.calls,
    expanded: toggle.getAttribute('aria-expanded'),
    sessionRows: container.querySelectorAll('.later-group-sessions > li')
      .length,
  })
  expect(snapshot()).toEqual({
    callbackCalls: [[]],
    expanded: 'true',
    sessionRows: 1,
  })
})
