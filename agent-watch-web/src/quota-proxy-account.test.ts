import { describe, expect, it } from 'vitest'

import type { CliproxyApiAccount, CliproxyApiQuotaWindow } from '#agent-usage'
import { accountFlag, accountIssue } from '#quota-proxy-account'

const nowSeconds = 1_800_000_000

const noWindow: CliproxyApiQuotaWindow = {
  status: null,
  usedPercentage: null,
  resetsAt: null,
}

const someWindow: CliproxyApiQuotaWindow = {
  status: null,
  usedPercentage: 10,
  resetsAt: nowSeconds + 60,
}

function account(overrides: Partial<CliproxyApiAccount> = {}) {
  return {
    id: 'a@example.com',
    label: null,
    status: null,
    statusMessage: null,
    disabled: false,
    unavailable: false,
    nextRetryAfter: null,
    cooldowns: null,
    quota: {
      observedAt: new Date(nowSeconds * 1_000).toISOString(),
      fiveHour: someWindow,
      sevenDay: someWindow,
    },
    ...overrides,
  } satisfies CliproxyApiAccount
}

const retryIn = (seconds: number) =>
  new Date((nowSeconds + seconds) * 1_000).toISOString()

describe('accountIssue', () => {
  it.each([
    {
      name: 'a healthy account has no issue',
      target: account(),
      expected: null,
    },
    {
      name: 'a disabled account is flagged even when it is also failing',
      target: account({ disabled: true, status: 'error' }),
      expected: { kind: 'disabled', note: 'disabled' },
    },
    {
      name: 'an unavailable account shows when it can be retried',
      target: account({
        unavailable: true,
        nextRetryAfter: retryIn(14 * 60),
      }),
      expected: { kind: 'unavailable', note: 'unavailable · retry 14m' },
    },
    {
      name: 'the retry time is taken from a cooldown when the account has none',
      target: account({
        unavailable: true,
        cooldowns: [{ retry_at: retryIn(30 * 60) }],
      }),
      expected: { kind: 'unavailable', note: 'unavailable · retry 30m' },
    },
    {
      name: 'a rejected credential is an auth error even though a retry is scheduled',
      target: account({
        status: 'error',
        unavailable: true,
        nextRetryAfter: retryIn(30 * 60),
        cooldowns: [{ reason: 'unauthorized', retry_at: retryIn(30 * 60) }],
      }),
      expected: { kind: 'error', note: 'auth error' },
    },
    {
      name: 'an invalid grant is an auth error',
      target: account({
        unavailable: true,
        cooldowns: [{ reason: 'invalid_grant', retry_at: retryIn(30 * 60) }],
      }),
      expected: { kind: 'error', note: 'auth error' },
    },
    {
      name: 'a quota cooldown is not an issue',
      target: account({
        status: 'error',
        unavailable: true,
        cooldowns: [{ reason: 'quota', retry_at: retryIn(30 * 60) }],
      }),
      expected: null,
    },
    {
      name: 'a credential quota cooldown is not an issue',
      target: account({
        status: 'error',
        unavailable: true,
        cooldowns: [{ reason: 'credential_quota', retry_at: retryIn(30 * 60) }],
      }),
      expected: null,
    },
    {
      name: 'a quota cooldown with no recorded windows remains no data yet',
      target: account({
        status: 'error',
        unavailable: true,
        cooldowns: [{ reason: 'quota', retry_at: retryIn(30 * 60) }],
        quota: { observedAt: null, fiveHour: noWindow, sevenDay: noWindow },
      }),
      expected: { kind: 'empty', note: 'no data yet' },
    },
    {
      name: 'an auth cooldown remains an issue when a quota cooldown is also present',
      target: account({
        status: 'error',
        unavailable: true,
        cooldowns: [
          { reason: 'credential_quota', retry_at: retryIn(30 * 60) },
          { reason: 'unauthorized', retry_at: retryIn(30 * 60) },
        ],
      }),
      expected: { kind: 'error', note: 'auth error' },
    },
    {
      name: 'a transient rate limit cooldown remains unavailable',
      target: account({
        unavailable: true,
        cooldowns: [
          { reason: 'transient_rate_limit', retry_at: retryIn(30 * 60) },
        ],
      }),
      expected: { kind: 'unavailable', note: 'unavailable · retry 30m' },
    },
    {
      name: 'a stale auth cooldown on an account that is serving requests is ignored',
      target: account({
        cooldowns: [{ reason: 'unauthorized', retry_at: retryIn(30 * 60) }],
      }),
      expected: null,
    },
    {
      name: 'an error without a retry time is an auth error',
      target: account({ status: 'error', nextRetryAfter: retryIn(-60) }),
      expected: { kind: 'error', note: 'auth error' },
    },
    {
      name: 'an unavailable account without a retry time has no countdown',
      target: account({ unavailable: true }),
      expected: { kind: 'unavailable', note: 'unavailable' },
    },
    {
      name: 'an account with no recorded window has no data yet',
      target: account({
        quota: { observedAt: null, fiveHour: noWindow, sevenDay: noWindow },
      }),
      expected: { kind: 'empty', note: 'no data yet' },
    },
    {
      name: 'an account with no 5h window and no 7d value has no data yet',
      target: account({
        quota: { observedAt: null, fiveHour: null, sevenDay: noWindow },
      }),
      expected: { kind: 'empty', note: 'no data yet' },
    },
    {
      name: 'an account with no 5h window and a 7d value is healthy',
      target: account({
        quota: { observedAt: null, fiveHour: null, sevenDay: someWindow },
      }),
      expected: null,
    },
  ])('$name', ({ target, expected }) => {
    expect(accountIssue(target, nowSeconds)).toEqual(expected)
  })
})

describe('accountFlag', () => {
  const observed = (secondsAgo: number) =>
    new Date((nowSeconds - secondsAgo) * 1_000).toISOString()

  it.each([
    {
      name: 'a fresh account with a 5h value has no flag',
      target: account(),
      expected: '',
    },
    {
      name: 'a missing 5h value is flagged as unknown',
      target: account({
        quota: {
          observedAt: observed(60),
          fiveHour: noWindow,
          sevenDay: someWindow,
        },
      }),
      expected: '5h unknown',
    },
    {
      name: 'a missing 5h value with an active full 7d window is marked used up',
      target: account({
        quota: {
          observedAt: observed(60),
          fiveHour: noWindow,
          sevenDay: { ...someWindow, usedPercentage: 100 },
        },
      }),
      expected: '7d used up',
    },
    {
      name: 'an expired full 7d value remains marked unknown',
      target: account({
        quota: {
          observedAt: observed(60),
          fiveHour: noWindow,
          sevenDay: {
            ...someWindow,
            usedPercentage: 100,
            resetsAt: nowSeconds,
          },
        },
      }),
      expected: '5h unknown',
    },
    {
      name: 'an old observation shows its age in hours',
      target: account({
        quota: {
          observedAt: observed(9 * 3_600 + 59),
          fiveHour: someWindow,
          sevenDay: someWindow,
        },
      }),
      expected: '9h ago',
    },
    {
      name: 'an observation over a day old shows its age in days',
      target: account({
        quota: {
          observedAt: observed(50 * 3_600),
          fiveHour: noWindow,
          sevenDay: someWindow,
        },
      }),
      expected: '5h unknown · 2d ago',
    },
    {
      name: 'an account with no 5h window shows only its age, even with a full 7d window',
      target: account({
        quota: {
          observedAt: observed(9 * 3_600),
          fiveHour: null,
          sevenDay: { ...someWindow, usedPercentage: 100 },
        },
      }),
      expected: '9h ago',
    },
  ])('$name', ({ target, expected }) => {
    expect(accountFlag(target, null, nowSeconds)).toBe(expected)
  })

  it('shows the issue instead of the quota flags', () => {
    expect(
      accountFlag(account(), { kind: 'error', note: 'auth error' }, nowSeconds),
    ).toBe('auth error')
  })
})
