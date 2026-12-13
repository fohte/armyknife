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
  current_skill_version: 'abcdef0123456789',
  version_in_context: '123456789abcdef0',
  context_skill_name: 'sample-role',
  injected_at: null,
  delivery_next_part: null,
  delivery_parts: null,
  error: null,
  status: 'applied',
}

function statusSnapshot() {
  const card = document.querySelector('.persistent-work-type-card-content')
  return {
    row:
      container
        .querySelector('.persistent-work-type-trigger')
        ?.textContent.replace(/\s+/g, ' ')
        .trim() ?? null,
    card:
      card === null
        ? null
        : {
            heading:
              card.querySelector('.persistent-work-type-card-heading')
                ?.textContent ?? null,
            state:
              card.querySelector('.persistent-work-type-card-state')
                ?.textContent ?? null,
            details: Array.from(
              card.querySelectorAll(
                '.persistent-work-type-card-detail, .persistent-work-type-card-field',
              ),
            ).map((field) => field.textContent.replace(/\s+/g, ' ').trim()),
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
      <PersistentWorkTypeStatus status={status} open skillModifiedAt={null} />,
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

it('shows the applied role in the composer row and status card', () => {
  renderStatus(appliedStatus)

  expect(statusSnapshot()).toEqual({
    row: 'sample-role',
    card: {
      heading: 'sample-role',
      state: 'Synced',
      details: [
        'Persistent role',
        'Skill/work/example-org/example-repo/.agents/skills/sample-role/SKILL.md',
        'Versionabcdef0',
        'Injected version1234567',
        'Last injectedNot injected yet',
      ],
      error: null,
    },
  })
})

it('shows a pending role update in the composer row and status card', () => {
  renderStatus({
    ...appliedStatus,
    current_skill_version: '123456789abcdef0',
    status: 'pending',
  })

  expect(statusSnapshot()).toEqual({
    row: 'sample-roleUpdate pending',
    card: {
      heading: 'sample-role',
      state: 'Update pending',
      details: [
        'Persistent role',
        'Skill/work/example-org/example-repo/.agents/skills/sample-role/SKILL.md',
        'Latest version1234567',
        'Injected version1234567',
        'Last injectedNot injected yet',
      ],
      error: null,
    },
  })
})

it('shows role delivery progress in the composer row and status card', () => {
  renderStatus({
    ...appliedStatus,
    delivery_next_part: 1,
    delivery_parts: 2,
    status: 'delivering',
  })

  expect(statusSnapshot()).toEqual({
    row: 'sample-roleDelivering 1/2',
    card: {
      heading: 'sample-role',
      state: 'Delivering 1/2',
      details: [
        'Persistent role',
        'Skill/work/example-org/example-repo/.agents/skills/sample-role/SKILL.md',
        'Versionabcdef0',
        'Injected version1234567',
        'Last injectedNot injected yet',
      ],
      error: null,
    },
  })
})

it('shows a role injection error in the composer row and status card', () => {
  renderStatus({
    ...appliedStatus,
    error: 'The role instructions could not be injected.',
    status: 'error',
  })

  expect(statusSnapshot()).toEqual({
    row: 'sample-roleInjection failed',
    card: {
      heading: 'sample-role',
      state: 'Injection failed',
      details: [
        'Persistent role',
        'Skill/work/example-org/example-repo/.agents/skills/sample-role/SKILL.md',
        'Versionabcdef0',
        'Injected version1234567',
        'Last injectedNot injected yet',
      ],
      error: 'The role instructions could not be injected.',
    },
  })
})

it('hides a non-persistent role from the composer row and status card', () => {
  renderStatus({
    ...appliedStatus,
    persistent: false,
    status: 'not_persistent',
  })

  expect(statusSnapshot()).toEqual({ row: null, card: null })
})
