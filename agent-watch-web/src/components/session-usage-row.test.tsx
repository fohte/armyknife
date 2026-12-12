import { renderToStaticMarkup } from 'react-dom/server'
import { expect, it } from 'vitest'

import type { SessionUsage } from '#agent-usage'
import { SessionUsageRow } from '#components/session-usage-row'

it('hides session rate limits while showing the remaining usage details', () => {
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

  expect(renderToStaticMarkup(<SessionUsageRow usage={usage} />)).toEqual(
    '<div aria-label="Session usage" class="session-usage-row" data-mobile="false" role="group"><span class="session-usage-engine" title="Claude Code">claude</span><span class="session-usage-model">Example Model</span><span class="session-usage-effort">(medium)</span><span aria-hidden="true" class="session-usage-separator">|</span><span class="session-usage-context"><span aria-label="Context used" aria-valuemax="100" aria-valuemin="0" aria-valuenow="37" class="session-usage-context-meter" role="meter"><span style="width:37%"></span></span><span>12.3k (37%)</span></span><span aria-hidden="true" class="session-usage-separator">|</span><span>v0.1.0</span></div>',
  )
})
