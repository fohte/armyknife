import {
  type CliproxyApiAccount,
  type CliproxyApiQuotaWindow,
  getExpectedUsagePercentage,
  type RateLimitWindow,
} from '#agent-usage'

const FIVE_HOUR_SECONDS = 18_000
const SEVEN_DAY_SECONDS = 604_800

export type PoolSegment = {
  accountId: string
  widthPercentage: number
  opacity: number
}

export type PoolRow = {
  window: RateLimitWindow | null
  segments: PoolSegment[]
}

// Adjacent accounts alternate shades so the stacked bar segments stay apart.
export function accountOpacity(index: number) {
  return index % 2 === 0 ? 1 : 0.5
}

// A snapshot cannot tell how much was used after its reset, so an expired
// window counts as unknown.
export function currentWindow(
  window: CliproxyApiQuotaWindow,
  windowSeconds: number,
  nowSeconds: number,
): RateLimitWindow | null {
  if (window.usedPercentage === null) return null
  if (window.resetsAt !== null && window.resetsAt <= nowSeconds) return null
  return {
    usedPercentage: window.usedPercentage,
    resetsAt: window.resetsAt,
    windowSeconds,
  }
}

export function accountWindows(
  account: CliproxyApiAccount,
  nowSeconds: number,
) {
  return {
    fiveHour: currentWindow(
      account.quota.fiveHour,
      FIVE_HOUR_SECONDS,
      nowSeconds,
    ),
    sevenDay: currentWindow(
      account.quota.sevenDay,
      SEVEN_DAY_SECONDS,
      nowSeconds,
    ),
  }
}

type PoolEntry = {
  used: number
  // The window whose elapsed share drives the pace marker and forecast.
  paced: RateLimitWindow | null
}

function elapsedRatio(window: RateLimitWindow, nowSeconds: number) {
  if (window.resetsAt === null) return null
  return (getExpectedUsagePercentage(window, nowSeconds) ?? 0) / 100
}

function poolRow(
  accounts: CliproxyApiAccount[],
  entries: (PoolEntry | null)[],
  resetsAt: number[],
  nowSeconds: number,
): PoolRow {
  const known = entries.filter((entry) => entry !== null)
  const segments = (share: (entry: PoolEntry) => number) =>
    accounts.map((account, i) => {
      const entry = entries[i]
      return {
        accountId: account.id,
        widthPercentage:
          entry === null || entry === undefined ? 0 : share(entry),
        opacity: accountOpacity(i),
      }
    })
  if (known.length === 0) return { window: null, segments: segments(() => 0) }
  const used = known.reduce((total, entry) => total + entry.used, 0)
  const ratios = known.flatMap((entry) => {
    const ratio =
      entry.paced === null ? null : elapsedRatio(entry.paced, nowSeconds)
    return ratio === null ? [] : [ratio]
  })
  const reset = resetsAt.length === 0 ? null : Math.min(...resetsAt)
  // The pool has no window of its own, so describe it as one that resets with
  // the soonest account and has elapsed as far as the accounts' mean.
  const meanElapsed =
    ratios.reduce((total, ratio) => total + ratio, 0) / (ratios.length || 1)
  const windowSeconds =
    reset === null || ratios.length === 0
      ? 0
      : (reset - nowSeconds) / (1 - meanElapsed)
  return {
    window: {
      usedPercentage: used / known.length,
      resetsAt: reset,
      windowSeconds,
    },
    segments: segments((entry) => entry.used / known.length),
  }
}

// The 5h row is "what this 5h window still allows": an account's 5h or 7d
// usage, whichever leaves less. An account without a 5h value counts by 7d.
export function buildProxyPool(
  accounts: CliproxyApiAccount[],
  nowSeconds: number,
): { fiveHour: PoolRow; sevenDay: PoolRow } {
  const windows = accounts.map((account) => accountWindows(account, nowSeconds))
  const fiveHourResets = windows.flatMap(
    ({ fiveHour }) => fiveHour?.resetsAt ?? [],
  )
  const sevenDayResets = windows.flatMap(
    ({ sevenDay }) => sevenDay?.resetsAt ?? [],
  )
  return {
    fiveHour: poolRow(
      accounts,
      windows.map(({ fiveHour, sevenDay }) =>
        fiveHour === null && sevenDay === null
          ? null
          : {
              used: Math.max(
                fiveHour?.usedPercentage ?? 0,
                sevenDay?.usedPercentage ?? 0,
              ),
              paced: fiveHour ?? sevenDay,
            },
      ),
      fiveHourResets.length > 0 ? fiveHourResets : sevenDayResets,
      nowSeconds,
    ),
    sevenDay: poolRow(
      accounts,
      windows.map(({ sevenDay }) =>
        sevenDay === null
          ? null
          : { used: sevenDay.usedPercentage, paced: sevenDay },
      ),
      sevenDayResets,
      nowSeconds,
    ),
  }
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

export function accountFlag(account: CliproxyApiAccount, nowSeconds: number) {
  return [
    account.quota.fiveHour.usedPercentage === null ? 'no 5h limit' : null,
    formatAge(account.quota.observedAt, nowSeconds),
  ]
    .filter((part) => part !== null)
    .join(' · ')
}
