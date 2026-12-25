import { renderToStaticMarkup } from 'react-dom/server'
import { expect, it } from 'vitest'

import type { SessionUsage } from '#agent-usage'
import { SessionUsageRow } from '#components/session-usage-row'

const usage: SessionUsage = {
  sessionId: 'example-session',
  engine: 'claude',
  model: 'Example Model',
  effort: 'medium',
  context: {
    usedTokens: 12_345,
    windowTokens: 200_000,
    usedPercentage: 37,
  },
  rateLimits: {
    fiveHour: {
      usedPercentage: 23,
      resetsAt: 1_900_000_000,
      windowSeconds: 18_000,
    },
    sevenDay: {
      usedPercentage: 58,
      resetsAt: 1_900_500_000,
      windowSeconds: 604_800,
    },
  },
  version: '0.1.0',
  observedAt: '2030-01-01T00:00:00Z',
}

const meter =
  '<span aria-label="Context used" aria-valuemax="100" aria-valuemin="0" aria-valuenow="37" class="session-usage-percentage" role="meter">37%</span>'

function phoneRow(values: string) {
  return `<div aria-label="Session usage" class="session-usage-row" data-mobile="true" role="group"><span class="session-usage-values">${values}</span></div>`
}

it.each([
  {
    name: 'shows the model, effort, and context used on a phone',
    overrides: {},
    expected: phoneRow(
      `<span class="session-usage-model">Example Model</span><span>medium</span>${meter}`,
    ),
  },
  {
    name: 'shows a model without effort and context on a phone',
    overrides: { effort: null, context: null },
    expected: phoneRow(
      '<span class="session-usage-model">Example Model</span>',
    ),
  },
  {
    name: 'shows an effort without model and context on a phone',
    overrides: { model: null, context: null },
    expected: phoneRow('<span>medium</span>'),
  },
  {
    name: 'omits a missing model and effort on a phone',
    overrides: { model: null, effort: null },
    expected: phoneRow(meter),
  },
  {
    name: 'omits missing context on a phone',
    overrides: { context: null },
    expected: phoneRow(
      '<span class="session-usage-model">Example Model</span><span>medium</span>',
    ),
  },
  {
    name: 'hides the phone row that would only have the engine and version',
    overrides: { model: null, effort: null, context: null },
    expected: '',
  },
])('$name', ({ overrides, expected }) => {
  expect(
    renderToStaticMarkup(
      <SessionUsageRow isMobile usage={{ ...usage, ...overrides }} />,
    ),
  ).toEqual(expected)
})

it('hides session rate limits while showing the remaining usage details', () => {
  expect(renderToStaticMarkup(<SessionUsageRow usage={usage} />)).toEqual(
    '<div aria-label="Session usage" class="session-usage-row" data-mobile="false" role="group"><span class="session-usage-engine" title="Claude Code">claude</span><span class="session-usage-model">Example Model</span><span class="session-usage-effort">(medium)</span><span aria-hidden="true" class="session-usage-separator">|</span><span class="session-usage-context"><span aria-label="Context used" aria-valuemax="100" aria-valuemin="0" aria-valuenow="37" class="session-usage-context-meter" role="meter"><span style="width:37%"></span></span><span>12.3k (37%)</span></span><span aria-hidden="true" class="session-usage-separator">|</span><span>v0.1.0</span></div>',
  )
})
