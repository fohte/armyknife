import { describe, expect, it } from 'vitest'

import {
  type CliproxyApiAccount,
  type CliproxyApiQuotaWindow,
  getExpectedUsagePercentage,
} from '#agent-usage'
import { buildProxyPool } from '#quota-proxy-pool'

const nowSeconds = 1_800_000_000

const noWindow: CliproxyApiQuotaWindow = {
  status: null,
  usedPercentage: null,
  resetsAt: null,
}

function window(
  usedPercentage: number,
  resetsInSeconds: number,
): CliproxyApiQuotaWindow {
  return {
    status: null,
    usedPercentage,
    resetsAt: nowSeconds + resetsInSeconds,
  }
}

function account(
  id: string,
  fiveHour: CliproxyApiQuotaWindow,
  sevenDay: CliproxyApiQuotaWindow,
  observedAt: string | null = null,
): CliproxyApiAccount {
  return {
    id,
    label: id,
    status: null,
    statusMessage: null,
    disabled: false,
    unavailable: false,
    nextRetryAfter: null,
    cooldowns: null,
    quota: { observedAt, fiveHour, sevenDay },
  }
}

// The elapsed share is rounded so the assertion does not depend on the
// floating-point window length that stands in for the pool.
function summarize(row: ReturnType<typeof buildProxyPool>['fiveHour']) {
  return {
    used: row.window?.usedPercentage ?? null,
    resetsAt: row.window?.resetsAt ?? null,
    elapsedPercentage:
      row.window === null
        ? null
        : Math.round(getExpectedUsagePercentage(row.window, nowSeconds) ?? 0),
    segments: row.segments.map(
      ({ accountId, widthPercentage, opacity }) =>
        [accountId, widthPercentage, opacity] as const,
    ),
  }
}

function summarizePool(pool: ReturnType<typeof buildProxyPool>) {
  return {
    fiveHour: summarize(pool.fiveHour),
    sevenDay: summarize(pool.sevenDay),
  }
}

const weeklyOnly = account('main@example.com', noWindow, window(62, 262_800))
const both = account('sub@example.com', window(40, 7_800), window(30, 439_200))

describe('buildProxyPool', () => {
  it('pools 7d usage and counts each account by what the 5h window still allows', () => {
    const pool = buildProxyPool([weeklyOnly, both], nowSeconds)

    expect(summarizePool(pool)).toEqual({
      fiveHour: {
        used: 51,
        resetsAt: nowSeconds + 7_800,
        elapsedPercentage: 57,
        segments: [
          ['main@example.com', 31, 1],
          ['sub@example.com', 20, 0.5],
        ],
      },
      sevenDay: {
        used: 46,
        resetsAt: nowSeconds + 262_800,
        elapsedPercentage: 42,
        segments: [
          ['main@example.com', 31, 1],
          ['sub@example.com', 15, 0.5],
        ],
      },
    })
  })

  it('leaves out accounts without a current value instead of counting them as unused', () => {
    const expired = account('old@example.com', window(99, -60), window(99, -60))
    const pool = buildProxyPool([expired, both], nowSeconds)

    expect(summarizePool(pool)).toEqual({
      fiveHour: {
        used: 40,
        resetsAt: nowSeconds + 7_800,
        elapsedPercentage: 57,
        segments: [
          ['old@example.com', 0, 1],
          ['sub@example.com', 40, 0.5],
        ],
      },
      sevenDay: {
        used: 30,
        resetsAt: nowSeconds + 439_200,
        elapsedPercentage: 27,
        segments: [
          ['old@example.com', 0, 1],
          ['sub@example.com', 30, 0.5],
        ],
      },
    })
  })

  it('follows the 7d windows in the 5h row when no account has a 5h value', () => {
    const pool = buildProxyPool(
      [
        account('a@example.com', noWindow, window(60, 262_800)),
        account('b@example.com', noWindow, window(20, 439_200)),
      ],
      nowSeconds,
    )
    const weekly = {
      used: 40,
      resetsAt: nowSeconds + 262_800,
      elapsedPercentage: 42,
      segments: [
        ['a@example.com', 30, 1],
        ['b@example.com', 10, 0.5],
      ],
    }

    expect(summarizePool(pool)).toEqual({ fiveHour: weekly, sevenDay: weekly })
  })

  it('counts a failing account as used up and leaves out one with no data yet', () => {
    const failing = {
      ...account('team@example.com', noWindow, window(5, 60)),
      status: 'error',
    }
    const pool = buildProxyPool(
      [failing, account('new@example.com', noWindow, noWindow), both],
      nowSeconds,
    )

    expect(summarizePool(pool)).toEqual({
      fiveHour: {
        used: 70,
        resetsAt: nowSeconds + 7_800,
        elapsedPercentage: 57,
        segments: [
          ['sub@example.com', 20, 1],
          ['team@example.com', 50, 0.25],
          ['new@example.com', 0, 1],
        ],
      },
      sevenDay: {
        used: 65,
        resetsAt: nowSeconds + 439_200,
        elapsedPercentage: 27,
        segments: [
          ['sub@example.com', 15, 1],
          ['team@example.com', 50, 0.25],
          ['new@example.com', 0, 1],
        ],
      },
    })
    expect(pool.issues).toEqual({
      count: 2,
      worstKind: 'error',
      text: 'team@example.com: auth error, new@example.com: no data yet',
    })
  })

  it('has no pool window when no account has a value', () => {
    const pool = buildProxyPool(
      [account('main@example.com', noWindow, noWindow)],
      nowSeconds,
    )

    expect(summarizePool(pool)).toEqual({
      fiveHour: {
        used: null,
        resetsAt: null,
        elapsedPercentage: null,
        segments: [['main@example.com', 0, 1]],
      },
      sevenDay: {
        used: null,
        resetsAt: null,
        elapsedPercentage: null,
        segments: [['main@example.com', 0, 1]],
      },
    })
  })
})
