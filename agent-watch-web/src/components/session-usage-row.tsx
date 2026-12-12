import '#components/session-usage-row.css'

import { formatTokenCount, type SessionUsage } from '#agent-usage'

type SessionUsageRowProps = {
  usage: SessionUsage | null
  isMobile?: boolean
}

export function SessionUsageRow({
  usage,
  isMobile = false,
}: SessionUsageRowProps) {
  if (usage === null) return null
  const context = usage.context
  return (
    <div
      aria-label="Session usage"
      className="session-usage-row"
      data-mobile={isMobile ? 'true' : 'false'}
      role="group"
    >
      <span
        className="session-usage-engine"
        title={usage.engine === 'claude' ? 'Claude Code' : 'Codex'}
      >
        {usage.engine === 'claude' ? 'claude' : 'codex'}
      </span>
      {usage.model !== null ? (
        <span className="session-usage-model">{usage.model}</span>
      ) : null}
      {usage.effort !== null ? (
        <span className="session-usage-effort">({usage.effort})</span>
      ) : null}
      {context !== null ? (
        <>
          <span aria-hidden="true" className="session-usage-separator">
            |
          </span>
          <span className="session-usage-context">
            <span
              aria-label="Context used"
              aria-valuemax={100}
              aria-valuemin={0}
              aria-valuenow={context.usedPercentage}
              className="session-usage-context-meter"
              role="meter"
            >
              <span
                style={{
                  width: `${String(Math.min(100, context.usedPercentage))}%`,
                }}
              />
            </span>
            <span>
              {formatTokenCount(context.usedTokens)} (
              {String(context.usedPercentage)}%)
            </span>
          </span>
        </>
      ) : null}
      {usage.version !== null ? (
        <>
          <span aria-hidden="true" className="session-usage-separator">
            |
          </span>
          <span>
            {usage.version.startsWith('v')
              ? usage.version
              : `v${usage.version}`}
          </span>
        </>
      ) : null}
    </div>
  )
}
