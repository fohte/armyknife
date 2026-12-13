import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import { PersistentWorkTypeStatus } from '#components/persistent-work-type-status'
import type { WorkTypeStatus } from '#work-type-api'

let container: HTMLDivElement
let root: Root | null = null

const appliedStatus: WorkTypeStatus = {
  session_id: 'sample-session',
  engine: 'claude',
  work_type: 'sample-role',
  pinned: true,
  persistent: true,
  current_skill_path:
    '/work/example-org/example-repo/.agents/skills/sample-role/SKILL.md',
  current_skill_version: '123456789abcdef0',
  version_in_context: '123456789abcdef0',
  context_skill_name: 'sample-role',
  injected_at: '2026-12-01T10:42:00.000Z',
  delivery_next_part: null,
  delivery_parts: null,
  error: null,
  status: 'applied',
}

function statusSnapshot() {
  const card = document.querySelector('.persistent-work-type-card-content')
  const injectedValue = (value: string) =>
    value.replace(/\d{2}:\d{2} \(.+\)$/, 'HH:MM (elapsed)')
  const changedValue = (value: string) =>
    value.replace(/changed \d{2}:\d{2}$/, 'changed HH:MM')
  return {
    row:
      container
        .querySelector('.persistent-work-type-trigger')
        ?.textContent.replace(/\s+/g, ' ')
        .trim() ?? null,
    rowStatusClass:
      container.querySelector('.persistent-work-type-trigger-state')
        ?.className ?? null,
    card:
      card === null
        ? null
        : {
            heading:
              card.querySelector('.persistent-work-type-card-title')
                ?.textContent ?? null,
            role:
              card.querySelector('.persistent-work-type-card-name-row strong')
                ?.textContent ?? null,
            persistent:
              card.querySelector('.persistent-work-type-card-badge')
                ?.textContent ?? null,
            state:
              card.querySelector('.persistent-work-type-card-state')
                ?.textContent ?? null,
            details: Array.from(
              card.querySelectorAll('.persistent-work-type-card-field'),
            ).map((field) => {
              const label = field.querySelector('dt')?.textContent ?? ''
              const value = field.querySelector('dd')?.textContent ?? ''
              const normalized =
                label === 'Injected'
                  ? injectedValue(value)
                  : label === 'Latest'
                    ? changedValue(value)
                    : value
              return `${label}:${normalized}`
            }),
            error:
              card.querySelector('.persistent-work-type-card-error')
                ?.textContent ?? null,
          },
  }
}

function renderStatus(status: WorkTypeStatus) {
  root = createRoot(container)
  act(() => {
    root?.render(
      <PersistentWorkTypeStatus
        status={status}
        open
        skillModifiedAt="2026-12-01T10:51:00.000Z"
      />,
    )
  })
}

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  document.body.append(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.unstubAllGlobals()
})

it('shows the applied role trigger and status card', () => {
  renderStatus(appliedStatus)

  expect(statusSnapshot()).toEqual({
    row: 'sample-role',
    rowStatusClass: null,
    card: {
      heading: 'Role',
      role: 'sample-role',
      persistent: 'persistent',
      state: 'Latest injected',
      details: [
        'Skill:/work/example-org/example-repo/.agents/skills/sample-role/SKILL.md',
        'Injected:1234567 · HH:MM (elapsed)',
      ],
      error: null,
    },
  })
})

it('shows a pending role update in the trigger and status card', () => {
  renderStatus({
    ...appliedStatus,
    current_skill_version: 'abcdef0123456789',
    status: 'pending',
  })

  expect(statusSnapshot()).toEqual({
    row: 'sample-role· update pending',
    rowStatusClass: 'persistent-work-type-trigger-state is-pending',
    card: {
      heading: 'Role',
      role: 'sample-role',
      persistent: 'persistent',
      state: 'Waiting for the next hook',
      details: [
        'Skill:/work/example-org/example-repo/.agents/skills/sample-role/SKILL.md',
        'Injected:1234567 · HH:MM (elapsed)',
        'Latest:abcdef0 · changed HH:MM',
      ],
      error: null,
    },
  })
})

it('shows role delivery progress in the trigger and status card', () => {
  renderStatus({
    ...appliedStatus,
    current_skill_version: 'abcdef0123456789',
    delivery_next_part: 1,
    delivery_parts: 2,
    status: 'delivering',
  })

  expect(statusSnapshot()).toEqual({
    row: 'sample-role· delivering 1/2',
    rowStatusClass: 'persistent-work-type-trigger-state is-delivering',
    card: {
      heading: 'Role',
      role: 'sample-role',
      persistent: 'persistent',
      state: 'Delivering 1/2',
      details: [
        'Skill:/work/example-org/example-repo/.agents/skills/sample-role/SKILL.md',
        'Injected:1234567 · HH:MM (elapsed)',
        'Latest:abcdef0 · changed HH:MM',
      ],
      error: null,
    },
  })
})

it('shows a role injection error in the trigger and status card', () => {
  renderStatus({
    ...appliedStatus,
    error: 'The role instructions could not be injected.',
    status: 'error',
  })

  expect(statusSnapshot()).toEqual({
    row: 'sample-role· injection failed',
    rowStatusClass: 'persistent-work-type-trigger-state is-error',
    card: {
      heading: 'Role',
      role: 'sample-role',
      persistent: 'persistent',
      state: 'Injection failed',
      details: [
        'Skill:/work/example-org/example-repo/.agents/skills/sample-role/SKILL.md',
        'Injected:1234567 · HH:MM (elapsed)',
      ],
      error: 'The role instructions could not be injected.',
    },
  })
})

it('hides a non-persistent role trigger and status card', () => {
  renderStatus({
    ...appliedStatus,
    persistent: false,
    status: 'not_persistent',
  })

  expect(statusSnapshot()).toEqual({
    row: null,
    rowStatusClass: null,
    card: null,
  })
})
