import '#components/quota-panel.css'

import {
  formatResetTime,
  getExpectedUsagePercentage,
  getUsageLandingDescription,
  getUsageSeverity,
  type RateLimitWindow,
} from '#agent-usage'
import { UsagePaceIndicator } from '#components/usage-pace-indicator'
import type { PoolSegment } from '#quota-proxy-pool'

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
  segments = null,
}: {
  engine: string
  label: string
  usedPercentage: number | null
  ariaValueNow?: number
  ariaValueText: string
  expectedPercentage?: number | null
  segments?: PoolSegment[] | null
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
      {usedPercentage !== null && segments === null ? (
        <span
          className="quota-meter-fill"
          style={{
            width: `${String(Math.max(0, Math.min(100, usedPercentage)))}%`,
            backgroundColor: color,
          }}
        />
      ) : null}
      {usedPercentage !== null && segments !== null ? (
        <span className="quota-meter-segments">
          {segments.map((segment) => (
            <span
              className="quota-meter-segment"
              key={segment.accountId}
              style={{
                width: `${String(segment.widthPercentage)}%`,
                backgroundColor: color,
                opacity: segment.opacity,
              }}
            />
          ))}
        </span>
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

export function QuotaWindow({
  engine,
  label,
  window,
  nowSeconds,
  segments = null,
}: {
  engine: string
  label: string
  window: RateLimitWindow | null
  nowSeconds: number
  // Per-account shares that stack into the used fill (proxy pool only).
  segments?: PoolSegment[] | null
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
        segments={segments}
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
