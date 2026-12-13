import '#components/session-usage-row.css'

import { formatTokenCount, type SessionUsage } from '#agent-usage'
import { PersistentWorkTypeStatus } from '#components/persistent-work-type-status'
import type { WorkTypeStatus } from '#work-type-api'

type SessionUsageRowProps = {
  usage: SessionUsage | null
  workTypeStatus?: WorkTypeStatus | null
  skillModifiedAt?: string | null
  roleOpen?: boolean
  isMobile?: boolean
}

export function SessionUsageRow({
  usage,
  workTypeStatus = null,
  skillModifiedAt = null,
  roleOpen,
  isMobile = false,
}: SessionUsageRowProps) {
  const visibleRoleStatus =
    workTypeStatus !== null &&
    workTypeStatus.work_type !== null &&
    (workTypeStatus.status === 'applied' ||
      workTypeStatus.status === 'pending' ||
      workTypeStatus.status === 'delivering' ||
      workTypeStatus.status === 'error')
      ? workTypeStatus
      : null
  if (usage === null && visibleRoleStatus === null) return null
  const context = usage?.context ?? null
  return (
    <div
      aria-label="Session usage"
      className="session-usage-row"
      data-mobile={isMobile ? 'true' : 'false'}
      role="group"
    >
      {visibleRoleStatus === null ? null : (
        <>
          <PersistentWorkTypeStatus
            isMobile={isMobile}
            open={roleOpen}
            skillModifiedAt={skillModifiedAt}
            status={visibleRoleStatus}
          />
          <span aria-hidden="true" className="session-usage-separator">
            |
          </span>
        </>
      )}
      {usage === null ? null : (
        <>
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
        </>
      )}
    </div>
  )
}
