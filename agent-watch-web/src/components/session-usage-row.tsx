import '#components/session-usage-row.css'

import {
  formatTokenCount,
  formatVersion,
  type SessionUsage,
} from '#agent-usage'
import {
  isVisiblePersistentWorkTypeStatus,
  PersistentWorkTypeStatus,
} from '#components/persistent-work-type-status'
import type { WorkTypeStatus } from '#work-type-api'

type SessionUsageRowProps = {
  usage: SessionUsage | null
  workTypeStatus?: WorkTypeStatus | null
  skillModifiedAt?: string | null
  roleOpen?: boolean | undefined
  isMobile?: boolean
}

export function SessionUsageRow({
  usage,
  workTypeStatus = null,
  skillModifiedAt = null,
  roleOpen,
  isMobile = false,
}: SessionUsageRowProps) {
  const visibleRoleStatus = isVisiblePersistentWorkTypeStatus(workTypeStatus)
    ? workTypeStatus
    : null
  const context = usage?.context ?? null
  // The phone line leaves out the engine and version.
  const hasUsage = isMobile
    ? (usage?.model ?? usage?.effort ?? context) !== null
    : usage !== null
  if (!hasUsage && visibleRoleStatus === null) return null
  return (
    <div
      aria-label="Session usage"
      className="session-usage-row"
      data-mobile={isMobile ? 'true' : 'false'}
      role="group"
    >
      {visibleRoleStatus === null ? null : (
        <PersistentWorkTypeStatus
          isMobile={isMobile}
          open={roleOpen}
          skillModifiedAt={skillModifiedAt}
          status={visibleRoleStatus}
        />
      )}
      {!isMobile && visibleRoleStatus !== null && usage !== null ? (
        <span aria-hidden="true" className="session-usage-separator">
          |
        </span>
      ) : null}
      {usage === null || !hasUsage ? null : isMobile ? (
        <span className="session-usage-values">
          {usage.model !== null ? (
            <span className="session-usage-model">{usage.model}</span>
          ) : null}
          {usage.effort !== null ? <span>{usage.effort}</span> : null}
          {context !== null ? (
            <span
              aria-label="Context used"
              aria-valuemax={100}
              aria-valuemin={0}
              aria-valuenow={context.usedPercentage}
              className="session-usage-percentage"
              role="meter"
            >
              {String(context.usedPercentage)}%
            </span>
          ) : null}
        </span>
      ) : (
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
              <span>{formatVersion(usage.version)}</span>
            </>
          ) : null}
        </>
      )}
    </div>
  )
}
