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
        target={{
          kind: 'pr',
          href: 'https://example.test/repo/pull/731',
          reference: 'PR #731',
          title: 'Improve upload retries',
          state: 'Waiting',
        }}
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
    toggleLabel: toggle.getAttribute('aria-label'),
    expanded: toggle.getAttribute('aria-expanded'),
    controlsTargetMatches:
      toggle.getAttribute('aria-controls') ===
      container.querySelector('.later-group-sessions')?.id,
    sessionRows: container.querySelectorAll('.later-group-sessions > li')
      .length,
    countRole: container
      .querySelector('.later-group-counts')
      ?.getAttribute('role'),
  })
  expect(snapshot()).toEqual({
    callbackCalls: [[]],
    toggleLabel: 'Fold PR #731',
    expanded: 'true',
    controlsTargetMatches: true,
    sessionRows: 1,
    countRole: null,
  })
})

it('shows one waiting target in the phone group header', () => {
  container.style.width = '422px'
  root = createRoot(container)
  act(() => {
    root?.render(
      <LaterGroup
        target={{
          kind: 'pr',
          href: 'https://example.test/fixture-org/repo/pull/732',
          reference: 'PR #732',
          title: 'Improve fictional upload retries',
          state: 'Waiting',
        }}
        sessionCount="1 session"
        open
        onToggle={() => undefined}
        size="phone"
      >
        <li>Review the fictional retry policy</li>
      </LaterGroup>,
    )
  })

  const snapshot = () => ({
    itemCount: container.querySelectorAll('.later-group-item').length,
    label: container.querySelector('.later-group')?.getAttribute('aria-label'),
    state: container.querySelector('.later-group-state')?.textContent,
  })

  expect(snapshot()).toEqual({
    itemCount: 1,
    label: 'Waiting for PR #732',
    state: 'Waiting',
  })
})
