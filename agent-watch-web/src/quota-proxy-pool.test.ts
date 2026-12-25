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
  fiveHour: CliproxyApiQuotaWindow | null,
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
  if (row === null) return null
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

function summarizePoolWithIssues(pool: ReturnType<typeof buildProxyPool>) {
  return { summary: summarizePool(pool), issues: pool.issues }
}

const weeklyOnly = account('main@example.com', noWindow, window(62, 262_800))
const both = account('sub@example.com', window(40, 7_800), window(30, 439_200))

describe('buildProxyPool', () => {
  it('excludes accounts without a 5h value from the 5h pool', () => {
    const pool = buildProxyPool([weeklyOnly, both], nowSeconds)

    expect(summarizePool(pool)).toEqual({
      fiveHour: {
        used: 40,
        resetsAt: nowSeconds + 7_800,
        elapsedPercentage: 57,
        segments: [
          ['main@example.com', 0, 1],
          ['sub@example.com', 40, 0.5],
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

  it('leaves the 5h row empty when no account has a 5h value', () => {
    const pool = buildProxyPool(
      [
        account('a@example.com', noWindow, window(60, 262_800)),
        account('b@example.com', noWindow, window(20, 439_200)),
      ],
      nowSeconds,
    )
    expect(summarizePool(pool)).toEqual({
      fiveHour: {
        used: null,
        resetsAt: null,
        elapsedPercentage: null,
        segments: [
          ['a@example.com', 0, 1],
          ['b@example.com', 0, 0.5],
        ],
      },
      sevenDay: {
        used: 40,
        resetsAt: nowSeconds + 262_800,
        elapsedPercentage: 42,
        segments: [
          ['a@example.com', 30, 1],
          ['b@example.com', 10, 0.5],
        ],
      },
    })
  })

  it('counts a failing account as used up only in 7d and leaves out one with no data yet', () => {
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
        used: 40,
        resetsAt: nowSeconds + 7_800,
        elapsedPercentage: 57,
        segments: [
          ['sub@example.com', 40, 1],
          ['team@example.com', 0, 0.25],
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

  it('keeps quota cooldown accounts out of issues and the 5h pool', () => {
    const quotaExhausted = {
      ...account('weekly@example.com', noWindow, window(100, 262_800)),
      status: 'error',
      unavailable: true,
      cooldowns: [
        {
          reason: 'credential_quota',
          retry_at: new Date((nowSeconds + 262_800) * 1_000).toISOString(),
        },
      ],
    }
    const pool = buildProxyPool([quotaExhausted, both], nowSeconds)

    expect(summarizePoolWithIssues(pool)).toEqual({
      summary: {
        fiveHour: {
          used: 40,
          resetsAt: nowSeconds + 7_800,
          elapsedPercentage: 57,
          segments: [
            ['weekly@example.com', 0, 1],
            ['sub@example.com', 40, 0.5],
          ],
        },
        sevenDay: {
          used: 65,
          resetsAt: nowSeconds + 262_800,
          elapsedPercentage: 42,
          segments: [
            ['weekly@example.com', 50, 1],
            ['sub@example.com', 15, 0.5],
          ],
        },
      },
      issues: { count: 0, worstKind: null, text: '' },
    })
  })

  const without = account('none@example.com', null, window(20, 439_200))
  const unknown = account('unknown@example.com', noWindow, window(20, 439_200))
  const failingWithout = { ...without, status: 'error' }
  const failingUnknown = { ...unknown, status: 'error' }

  it.each([
    {
      name: 'every account has no 5h window',
      accounts: [without],
      shown: false,
    },
    {
      name: 'the only account that may have a 5h window has an issue',
      accounts: [without, failingUnknown],
      shown: false,
    },
    {
      name: 'every account has an issue and one has no 5h window',
      accounts: [failingWithout, failingUnknown],
      shown: false,
    },
    {
      name: 'a healthy account may have a 5h window',
      accounts: [failingWithout, unknown],
      shown: true,
    },
    {
      name: 'a healthy account has a 5h window',
      accounts: [without, both],
      shown: true,
    },
    {
      name: 'no account is known to lack a 5h window',
      accounts: [failingUnknown],
      shown: true,
    },
  ])('decides whether to show the 5h row when $name', (testCase) => {
    const pool = buildProxyPool(testCase.accounts, nowSeconds)

    expect(pool.fiveHour !== null).toBe(testCase.shown)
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
