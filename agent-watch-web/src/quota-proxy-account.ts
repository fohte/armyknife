import { type CliproxyApiAccount, formatResetTime } from '#agent-usage'

export type AccountIssue = {
  kind: 'error' | 'unavailable' | 'disabled' | 'empty'
  note: string
}

// CLIProxyAPI sets these cooldown reasons when the credential itself is
// rejected, and it still schedules a retry for them.
const AUTH_FAILURE_REASONS = ['unauthorized', 'invalid_grant']
const QUOTA_COOLDOWN_REASONS = ['quota', 'credential_quota']

function cooldownEntries(
  account: CliproxyApiAccount,
): Record<string, unknown>[] {
  if (!Array.isArray(account.cooldowns)) return []
  return account.cooldowns.filter(
    (cooldown: unknown): cooldown is Record<string, unknown> =>
      typeof cooldown === 'object' && cooldown !== null,
  )
}

// CLIProxyAPI reports retry times as RFC 3339 strings, either on the account
// or inside each cooldown entry.
function nextRetrySeconds(account: CliproxyApiAccount, nowSeconds: number) {
  const candidates: unknown[] = [
    account.nextRetryAfter,
    ...cooldownEntries(account).map((cooldown) => cooldown['retry_at']),
  ]
  const futureSeconds = candidates.flatMap((value) => {
    const seconds =
      typeof value === 'string' ? Math.floor(Date.parse(value) / 1_000) : NaN
    return Number.isFinite(seconds) && seconds > nowSeconds ? [seconds] : []
  })
  return futureSeconds.length === 0 ? null : Math.min(...futureSeconds)
}

// Accounts that cannot serve requests keep their last observed quota, which
// is not usable quota, so the pool counts them as used up.
export function accountIssue(
  account: CliproxyApiAccount,
  nowSeconds: number,
): AccountIssue | null {
  if (account.disabled) return { kind: 'disabled', note: 'disabled' }
  const failing = account.unavailable || account.status === 'error'
  if (
    failing &&
    cooldownEntries(account).some((cooldown) =>
      AUTH_FAILURE_REASONS.includes(String(cooldown['reason'])),
    )
  ) {
    return { kind: 'error', note: 'auth error' }
  }
  if (
    failing &&
    cooldownEntries(account).some((cooldown) =>
      QUOTA_COOLDOWN_REASONS.includes(String(cooldown['reason'])),
    )
  ) {
    if (
      account.quota.fiveHour.usedPercentage === null &&
      account.quota.sevenDay.usedPercentage === null
    ) {
      return { kind: 'empty', note: 'no data yet' }
    }
    return null
  }
  const retrySeconds = failing ? nextRetrySeconds(account, nowSeconds) : null
  if (retrySeconds !== null) {
    return {
      kind: 'unavailable',
      note: `unavailable · retry ${formatResetTime(retrySeconds, nowSeconds)}`,
    }
  }
  if (account.status === 'error') return { kind: 'error', note: 'auth error' }
  if (account.unavailable) return { kind: 'unavailable', note: 'unavailable' }
  if (
    account.quota.fiveHour.usedPercentage === null &&
    account.quota.sevenDay.usedPercentage === null
  ) {
    return { kind: 'empty', note: 'no data yet' }
  }
  return null
}

function formatAge(observedAt: string | null, nowSeconds: number) {
  if (observedAt === null) return null
  const observedSeconds = Date.parse(observedAt) / 1_000
  if (!Number.isFinite(observedSeconds)) return null
  const hours = Math.floor((nowSeconds - observedSeconds) / 3_600)
  if (hours < 1) return null
  return hours < 24
    ? `${String(hours)}h ago`
    : `${String(Math.floor(hours / 24))}d ago`
}

// A response rejected at the weekly limit carries only 7d headers, so a
// missing 5h value does not mean the plan has no 5h window.
export function accountFlag(
  account: CliproxyApiAccount,
  issue: AccountIssue | null,
  nowSeconds: number,
) {
  if (issue !== null) return issue.note
  const fiveHourUnknown = account.quota.fiveHour.usedPercentage === null
  const sevenDayUsedUp =
    account.quota.sevenDay.usedPercentage !== null &&
    account.quota.sevenDay.usedPercentage >= 100 &&
    (account.quota.sevenDay.resetsAt === null ||
      account.quota.sevenDay.resetsAt > nowSeconds)
  return [
    fiveHourUnknown ? (sevenDayUsedUp ? '7d used up' : '5h unknown') : null,
    formatAge(account.quota.observedAt, nowSeconds),
  ]
    .filter((part) => part !== null)
    .join(' · ')
}
