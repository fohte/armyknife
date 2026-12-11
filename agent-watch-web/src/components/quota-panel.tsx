import '#components/quota-panel.css'

import {
  type CliproxyApiAccount,
  type CliproxyApiQuotaWindow,
  type CliproxyApiUsage,
  type EngineQuota,
  formatResetTime,
  getExpectedUsagePercentage,
  getUsageLandingDescription,
  getUsageSeverity,
  type RateLimitWindow,
} from '#agent-usage'
import { UsagePaceIndicator } from '#components/usage-pace-indicator'

type Quotas = {
  claude: EngineQuota | null
  codex: EngineQuota | null
}

type QuotaPanelProps = {
  quotas: Quotas | null
  cliProxyApi?: CliproxyApiUsage | null
  error?: boolean
  isMobile?: boolean
  nowSeconds?: number
}

function quotaColor(usedPercentage: number | null) {
  const severity = getUsageSeverity(usedPercentage)
  return severity === 'danger'
    ? '#f87171'
    : severity === 'warning'
      ? '#fbbf24'
      : '#d4d4d8'
}

function QuotaMeter({
  engine,
  label,
  usedPercentage,
  ariaValueNow,
  ariaValueText,
  expectedPercentage = null,
}: {
  engine: string
  label: string
  usedPercentage: number | null
  ariaValueNow?: number
  ariaValueText: string
  expectedPercentage?: number | null
}) {
  const color = quotaColor(usedPercentage)
  return (
    <span
      aria-label={`${engine} ${label} quota used`}
      aria-valuemax={100}
      aria-valuemin={0}
      aria-valuenow={ariaValueNow ?? usedPercentage ?? undefined}
      aria-valuetext={ariaValueText}
      className="quota-meter"
      role="meter"
    >
      {usedPercentage !== null ? (
        <span
          className="quota-meter-fill"
          style={{
            width: `${String(Math.max(0, Math.min(100, usedPercentage)))}%`,
            backgroundColor: color,
          }}
        />
      ) : null}
      {expectedPercentage !== null ? (
        <span
          aria-hidden="true"
          className="quota-meter-pace"
          style={{ left: `${String(expectedPercentage)}%` }}
        />
      ) : null}
    </span>
  )
}

function ProxyQuotaWindow({
  label,
  window,
  nowSeconds,
}: {
  label: string
  window: CliproxyApiQuotaWindow
  nowSeconds: number
}) {
  const expired = window.resetsAt !== null && window.resetsAt <= nowSeconds
  const usedPercentage =
    window.usedPercentage === null || expired
      ? null
      : Math.round(window.usedPercentage)
  return (
    <div className="quota-window">
      <span>{label}</span>
      <QuotaMeter
        ariaValueText={
          usedPercentage === null
            ? 'Unavailable'
            : `${String(usedPercentage)}% used`
        }
        engine="Claude account"
        label={label}
        usedPercentage={usedPercentage}
      />
      <span
        className="quota-window-percentage"
        style={{ color: quotaColor(usedPercentage) }}
      >
        {usedPercentage === null ? '--' : `${String(usedPercentage)}%`}
      </span>
      <span
        className="quota-window-forecast"
        title={window.status ?? undefined}
      >
        {window.status ?? '--'}
      </span>
      <span className="quota-window-reset">
        {formatResetTime(window.resetsAt, nowSeconds)}
      </span>
    </div>
  )
}

function formatObservedAge(observedAt: string | null, nowSeconds: number) {
  if (observedAt === null) return 'Quota not recorded'
  const observedSeconds = Date.parse(observedAt) / 1_000
  if (!Number.isFinite(observedSeconds)) return 'Observation time unknown'
  const elapsedSeconds = Math.max(0, nowSeconds - observedSeconds)
  if (elapsedSeconds < 60) return `Observed just now · ${observedAt}`
  if (elapsedSeconds < 3_600) {
    return `Observed ${String(Math.floor(elapsedSeconds / 60))}m ago · ${observedAt}`
  }
  if (elapsedSeconds < 86_400) {
    return `Observed ${String(Math.floor(elapsedSeconds / 3_600))}h ago · ${observedAt}`
  }
  return `Observed ${String(Math.floor(elapsedSeconds / 86_400))}d ago · ${observedAt}`
}

function formatAccountValue(value: unknown) {
  if (value === null || value === undefined) return null
  if (typeof value === 'string' || typeof value === 'number')
    return String(value)
  return JSON.stringify(value)
}

function cooldownRetryTimes(cooldowns: unknown) {
  if (!Array.isArray(cooldowns)) return []
  return cooldowns.flatMap((cooldown: unknown) => {
    if (
      cooldown === null ||
      typeof cooldown !== 'object' ||
      !('retry_at' in cooldown)
    ) {
      return []
    }
    const formatted = formatAccountValue(cooldown.retry_at)
    return formatted === null ? [] : [formatted]
  })
}

function retryAfterLabel(account: CliproxyApiAccount) {
  const retryTimes = [
    formatAccountValue(account.nextRetryAfter),
    ...cooldownRetryTimes(account.cooldowns),
  ].filter((value): value is string => value !== null)
  const uniqueRetryTimes = [...new Set(retryTimes)]
  return uniqueRetryTimes.length === 0
    ? ''
    : ` · retry after ${uniqueRetryTimes.join(', ')}`
}

function totalRemaining(
  accounts: CliproxyApiAccount[],
  window: 'fiveHour' | 'sevenDay',
  nowSeconds: number,
) {
  if (accounts.length === 0) return null
  const values = accounts.map((account) => {
    const quotaWindow = account.quota[window]
    if (quotaWindow.resetsAt !== null && quotaWindow.resetsAt <= nowSeconds) {
      return null
    }
    return quotaWindow.usedPercentage
  })
  const knownValues = values.filter((value): value is number => value !== null)
  if (knownValues.length !== accounts.length) return null
  return knownValues.reduce((total, value) => total + (100 - value), 0)
}

function renderTotal(value: number | null) {
  return value === null ? '--' : `${value.toFixed(1)}%`
}

function CliproxyApiAccountRow({
  account,
  nowSeconds,
}: {
  account: CliproxyApiAccount
  nowSeconds: number
}) {
  const status = [account.status, account.statusMessage]
    .filter((value) => value !== null)
    .join(': ')
  const name = account.label ?? account.id
  return (
    <div className="quota-proxy-account">
      <span className="quota-engine-name" title={account.id}>
        {name}
      </span>
      <span className="quota-proxy-state">
        {status || 'Status unavailable'}
        {account.disabled ? ' · disabled' : ''}
        {account.unavailable ? ' · unavailable' : ''}
        {retryAfterLabel(account)}
      </span>
      <ProxyQuotaWindow
        label="5h"
        nowSeconds={nowSeconds}
        window={account.quota.fiveHour}
      />
      <ProxyQuotaWindow
        label="7d"
        nowSeconds={nowSeconds}
        window={account.quota.sevenDay}
      />
      <span
        className="quota-proxy-observed"
        title={account.quota.observedAt ?? undefined}
      >
        {formatObservedAge(account.quota.observedAt, nowSeconds)}
      </span>
    </div>
  )
}

function QuotaWindow({
  engine,
  label,
  window,
  nowSeconds,
}: {
  engine: string
  label: string
  window: RateLimitWindow | null
  nowSeconds: number
}) {
  // A stored snapshot cannot tell us how much quota was used after its reset.
  const currentWindow =
    window !== null && window.resetsAt !== null && window.resetsAt <= nowSeconds
      ? null
      : window
  const usedPercentage =
    currentWindow === null ? null : Math.round(currentWindow.usedPercentage)
  const expectedPercentage =
    currentWindow === null
      ? null
      : getExpectedUsagePercentage(currentWindow, nowSeconds)
  const color = quotaColor(usedPercentage)
  const reset =
    currentWindow === null
      ? '--'
      : formatResetTime(currentWindow.resetsAt, nowSeconds)
  const landingDescription =
    currentWindow === null || usedPercentage === null
      ? null
      : getUsageLandingDescription(
          label,
          usedPercentage,
          currentWindow,
          nowSeconds,
        )
  return (
    <div className="quota-window" title={landingDescription ?? undefined}>
      <span>{label}</span>
      <QuotaMeter
        ariaValueNow={usedPercentage ?? 0}
        ariaValueText={
          landingDescription ??
          (usedPercentage === null
            ? 'Unavailable'
            : `${String(usedPercentage)}% used`)
        }
        engine={engine}
        expectedPercentage={expectedPercentage}
        label={label}
        usedPercentage={usedPercentage}
      />
      <span className="quota-window-percentage" style={{ color }}>
        {usedPercentage === null ? '--' : `${String(usedPercentage)}%`}
      </span>
      <span className="quota-window-forecast">
        <UsagePaceIndicator
          decorative
          label={label}
          nowSeconds={nowSeconds}
          usedPercentage={usedPercentage ?? 0}
          window={currentWindow}
        />
      </span>
      <span className="quota-window-reset">{reset}</span>
    </div>
  )
}

export function QuotaPanel({
  quotas,
  cliProxyApi = null,
  error = false,
  isMobile = false,
  nowSeconds = Math.floor(Date.now() / 1_000),
}: QuotaPanelProps) {
  const engines = [
    { id: 'claude', title: 'Claude Code', quota: quotas?.claude ?? null },
    { id: 'codex', title: 'Codex', quota: quotas?.codex ?? null },
  ] as const
  return (
    <section
      aria-label="Quota"
      className="quota-panel"
      data-mobile={isMobile ? 'true' : 'false'}
    >
      {engines.map(({ id, title, quota }) => (
        <div className="quota-engine" key={id}>
          <span className="quota-engine-name" title={title}>
            {id}
          </span>
          <QuotaWindow
            engine={id}
            label="5h"
            nowSeconds={nowSeconds}
            window={quota?.rateLimits.fiveHour ?? null}
          />
          <QuotaWindow
            engine={id}
            label="7d"
            nowSeconds={nowSeconds}
            window={quota?.rateLimits.sevenDay ?? null}
          />
        </div>
      ))}
      {cliProxyApi !== null ? (
        <div className="quota-proxy">
          <span className="quota-engine-name">Claude via CLIProxyAPI</span>
          {cliProxyApi.error !== null ? (
            <span className="quota-panel-error" role="status">
              CLIProxyAPI refresh failed: {cliProxyApi.error}
            </span>
          ) : null}
          {cliProxyApi.error === null && cliProxyApi.accounts.length === 0 ? (
            <span className="quota-proxy-state">No Claude accounts found</span>
          ) : null}
          {cliProxyApi.accounts.length > 0 ? (
            <>
              <div className="quota-proxy-total">
                <span>Remaining total</span>
                <span>
                  5h{' '}
                  {renderTotal(
                    totalRemaining(
                      cliProxyApi.accounts,
                      'fiveHour',
                      nowSeconds,
                    ),
                  )}
                  {' · '}
                  7d{' '}
                  {renderTotal(
                    totalRemaining(
                      cliProxyApi.accounts,
                      'sevenDay',
                      nowSeconds,
                    ),
                  )}
                </span>
              </div>
              {cliProxyApi.accounts.map((account) => (
                <CliproxyApiAccountRow
                  account={account}
                  key={account.id}
                  nowSeconds={nowSeconds}
                />
              ))}
              <span className="quota-proxy-note">
                Quota values come from each account’s last request and may be
                stale.
              </span>
            </>
          ) : null}
        </div>
      ) : null}
      {error ? (
        <span className="quota-panel-error" role="status">
          {quotas === null
            ? 'Usage unavailable'
            : 'Refresh failed; showing stale usage'}
        </span>
      ) : null}
    </section>
  )
}
