import '#index.css'

import { act } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

import type { SessionUsage } from '#agent-usage'
import { SessionUsageRow } from '#components/session-usage-row'
import type { WorkTypeStatus } from '#work-type-api'

let container: HTMLDivElement
let root: Root | null = null

const usage: SessionUsage = {
  sessionId: 'sample-session',
  engine: 'claude',
  model: null,
  effort: null,
  context: null,
  rateLimits: { fiveHour: null, sevenDay: null },
  version: null,
  observedAt: '2026-12-01T10:42:00.000Z',
}

const appliedStatus: WorkTypeStatus = {
  session_id: 'sample-session',
  engine: 'claude',
  work_type: 'sample-role',
  pinned: true,
  persistent: true,
  current_skill_path:
    '/work/example-org/example-repo/.agents/skills/sample-role/SKILL.md',
  current_skill_version: 'abcdef0123456789',
  version_in_context: 'abcdef0123456789',
  context_skill_name: 'sample-role',
  injected_at: '2026-12-01T10:42:00.000Z',
  delivery_next_part: null,
  delivery_parts: null,
  error: null,
  status: 'applied',
}

function rowSnapshot() {
  const row = container.querySelector('.session-usage-row')
  return row === null
    ? null
    : Array.from(row.children)
        .map((child) => child.textContent.replace(/\s+/g, ' ').trim())
        .filter((text) => text.length > 0)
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

it.each([
  {
    name: 'renders a role without usage data and omits a dangling separator',
    usage: null,
    status: appliedStatus,
    expected: ['sample-role'],
  },
  {
    name: 'places the role before the engine when both are available',
    usage,
    status: appliedStatus,
    expected: ['sample-role', '|', 'claude'],
  },
  {
    name: 'omits a non-persistent role and its separator',
    usage,
    status: {
      ...appliedStatus,
      persistent: false,
      status: 'not_persistent' as const,
    },
    expected: ['claude'],
  },
  {
    name: 'hides the row when neither usage nor a persistent role is available',
    usage: null,
    status: null,
    expected: null,
  },
])('$name', ({ usage: rowUsage, status, expected }) => {
  root = createRoot(container)
  act(() => {
    root?.render(<SessionUsageRow usage={rowUsage} workTypeStatus={status} />)
  })

  expect(rowSnapshot()).toEqual(expected)
})

const phoneUsage: SessionUsage = {
  ...usage,
  model: 'Example Model',
  effort: 'medium',
  context: {
    usedTokens: 84_300,
    windowTokens: 200_000,
    usedPercentage: 42,
  },
}

const pendingStatus: WorkTypeStatus = { ...appliedStatus, status: 'pending' }

it.each([
  {
    name: 'puts the role before the phone values without a separator',
    rowUsage: phoneUsage,
    expected: [
      ['persistent-work-type-trigger', 'sample-role'],
      ['session-usage-values', 'Example Modelmedium42%'],
    ],
  },
  {
    name: 'shows only the role on a phone when the usage has no phone values',
    rowUsage: usage,
    expected: [['persistent-work-type-trigger', 'sample-role']],
  },
])('$name', ({ rowUsage, expected }) => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionUsageRow
        isMobile
        usage={rowUsage}
        workTypeStatus={appliedStatus}
      />,
    )
  })

  expect(
    Array.from(
      container.querySelector('.session-usage-row')?.children ?? [],
      (child) => [child.className, child.textContent],
    ),
  ).toEqual(expected)
})

const longName = 'a-name-far-longer-than-the-phone-screen-is-wide'.repeat(2)

function phoneLayout() {
  const row = container.querySelector('.session-usage-row')
  const role = row?.querySelector('.persistent-work-type-trigger')
  const values = row?.querySelector('.session-usage-values')
  const percentage = row?.querySelector('.session-usage-percentage')
  if (!row || !values || !percentage) return null
  return {
    valuesBelowRole:
      role != null &&
      values.getBoundingClientRect().top >= role.getBoundingClientRect().bottom,
    percentageRightInset: Math.round(
      row.getBoundingClientRect().right -
        percentage.getBoundingClientRect().right,
    ),
    overflows: row.scrollWidth > row.clientWidth,
  }
}

it.each([
  {
    name: 'keeps the role and the values on one phone line',
    rowUsage: phoneUsage,
    status: appliedStatus,
    valuesBelowRole: false,
  },
  {
    name: 'keeps the context used at the right edge without a model',
    rowUsage: { ...phoneUsage, model: null },
    status: null,
    valuesBelowRole: false,
  },
  {
    name: 'moves the values together to the next line after a role state',
    rowUsage: phoneUsage,
    status: pendingStatus,
    valuesBelowRole: true,
  },
  {
    name: 'keeps long role and model names inside the phone screen',
    rowUsage: { ...phoneUsage, model: longName },
    status: { ...pendingStatus, work_type: longName },
    valuesBelowRole: true,
  },
])('$name', async ({ rowUsage, status, valuesBelowRole }) => {
  container.style.width = '390px'
  // Whether the values wrap depends on the glyph widths of the app's own font.
  await document.fonts.load("11.5px 'JetBrains Mono Variable'")
  root = createRoot(container)
  act(() => {
    root?.render(
      <SessionUsageRow isMobile usage={rowUsage} workTypeStatus={status} />,
    )
  })

  expect(phoneLayout()).toEqual({
    valuesBelowRole,
    percentageRightInset: 16,
    overflows: false,
  })
})
