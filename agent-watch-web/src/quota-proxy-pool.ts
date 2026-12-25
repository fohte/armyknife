import {
  type CliproxyApiAccount,
  type CliproxyApiQuotaWindow,
  getExpectedUsagePercentage,
  type RateLimitWindow,
} from '#agent-usage'
import { type AccountIssue, accountIssue } from '#quota-proxy-account'

const FIVE_HOUR_SECONDS = 18_000
const SEVEN_DAY_SECONDS = 604_800
// Accounts counted as used up share one faint shade at the end of the bar.
const USED_UP_OPACITY = 0.25

export type PoolSegment = {
  accountId: string
  widthPercentage: number
  opacity: number
}

type PoolRow = {
  window: RateLimitWindow | null
  segments: PoolSegment[]
}

type PoolAccount = {
  account: CliproxyApiAccount
  issue: AccountIssue | null
  // Shared by the account's segment in the pool bar and its swatch in the list.
  opacity: number
  // Only accounts without an issue have windows to show.
  windows: {
    fiveHour: RateLimitWindow | null
    sevenDay: RateLimitWindow | null
  }
}

// A snapshot cannot tell how much was used after its reset, so an expired
// window counts as unknown.
function currentWindow(
  window: CliproxyApiQuotaWindow | null,
  windowSeconds: number,
  nowSeconds: number,
): RateLimitWindow | null {
  if (window === null || window.usedPercentage === null) return null
  if (window.resetsAt !== null && window.resetsAt <= nowSeconds) return null
  return {
    usedPercentage: window.usedPercentage,
    resetsAt: window.resetsAt,
    windowSeconds,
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

// Used-up accounts last, accounts with no data (no segment) after them.
function segmentOrder(account: PoolAccount) {
  if (account.issue === null) return 0
  return account.issue.kind === 'empty' ? 2 : 1
}

function poolRow(
  accounts: PoolAccount[],
  entries: (PoolEntry | null)[],
  resetsAt: number[],
  nowSeconds: number,
): PoolRow {
  const known = entries.filter((entry) => entry !== null)
  const segments = (share: (entry: PoolEntry) => number) =>
    accounts
      .map((account, i) => {
        const entry = entries[i]
        return {
          order: segmentOrder(account),
          segment: {
            accountId: account.account.id,
            widthPercentage:
              entry === null || entry === undefined ? 0 : share(entry),
            opacity: account.opacity,
          },
        }
      })
      .sort((a, b) => a.order - b.order)
      .map(({ segment }) => segment)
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

const severityOrder = ['error', 'unavailable', 'disabled', 'empty'] as const

// The 5h row shows what the 5h window still allows, so only healthy accounts
// with a 5h value count. The 7d row counts issue accounts as fully used, except
// accounts with no data yet, which stay out. The 5h row is null when some
// account has no 5h window and no healthy account has or may have one.
export function buildProxyPool(
  accounts: CliproxyApiAccount[],
  nowSeconds: number,
) {
  let healthyCount = 0
  const poolAccounts: PoolAccount[] = accounts.map((account) => {
    const issue = accountIssue(account, nowSeconds)
    if (issue !== null) {
      return {
        account,
        issue,
        opacity: issue.kind === 'empty' ? 1 : USED_UP_OPACITY,
        windows: { fiveHour: null, sevenDay: null },
      }
    }
    // Adjacent accounts alternate shades so the stacked bar segments stay apart.
    const opacity = healthyCount % 2 === 0 ? 1 : 0.5
    healthyCount += 1
    return {
      account,
      issue,
      opacity,
      windows: {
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
      },
    }
  })
  const usedUp: PoolEntry = { used: 100, paced: null }
  const fiveHourResets = poolAccounts.flatMap(({ issue, windows }) =>
    issue === null ? (windows.fiveHour?.resetsAt ?? []) : [],
  )
  const sevenDayResets = poolAccounts.flatMap(
    ({ windows }) => windows.sevenDay?.resetsAt ?? [],
  )
  const issues = poolAccounts.flatMap(({ issue }) =>
    issue === null ? [] : [issue],
  )
  const hidesFiveHour =
    accounts.some((account) => account.quota.fiveHour === null) &&
    poolAccounts.every(
      ({ account, issue }) => issue !== null || account.quota.fiveHour === null,
    )
  return {
    accounts: poolAccounts,
    issues: {
      count: issues.length,
      worstKind:
        severityOrder.find((kind) => issues.some((i) => i.kind === kind)) ??
        null,
      text: poolAccounts
        .flatMap(({ account, issue }) =>
          issue === null
            ? []
            : [`${account.label ?? account.id}: ${issue.note}`],
        )
        .join(', '),
    },
    fiveHour: hidesFiveHour
      ? null
      : poolRow(
          poolAccounts,
          poolAccounts.map(({ issue, windows }) => {
            if (issue !== null || windows.fiveHour === null) return null
            return {
              used: Math.max(
                windows.fiveHour.usedPercentage,
                windows.sevenDay?.usedPercentage ?? 0,
              ),
              paced: windows.fiveHour,
            }
          }),
          fiveHourResets,
          nowSeconds,
        ),
    sevenDay: poolRow(
      poolAccounts,
      poolAccounts.map(({ issue, windows }) => {
        if (issue !== null) return issue.kind === 'empty' ? null : usedUp
        const { sevenDay } = windows
        return sevenDay === null
          ? null
          : { used: sevenDay.usedPercentage, paced: sevenDay }
      }),
      sevenDayResets,
      nowSeconds,
    ),
  }
}
