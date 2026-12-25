import '#components/session-info-sheet-summary.css'

import {
  formatTokenCount,
  formatVersion,
  type SessionUsage,
} from '#agent-usage'
import { ConversationRepoLine } from '#components/conversation-repo-line'
import { UNTITLED_SESSION_TITLE } from '#components/session-heading'
import type { Session } from '#types'

export function SessionInfoSheetSummary({
  session,
  usage,
  onSelectSession,
  worktreePathTooltipOpen,
}: {
  session: Pick<Session, 'parent' | 'repo' | 'branch' | 'worktreePath'>
  usage: SessionUsage | null
  onSelectSession: (id: string) => void
  worktreePathTooltipOpen?: boolean | undefined
}) {
  const { parent } = session
  const parentTitle =
    parent?.title == null || parent.title === ''
      ? UNTITLED_SESSION_TITLE
      : parent.title
  const context = usage?.context ?? null
  const measures = [
    context === null
      ? null
      : `${formatTokenCount(context.usedTokens)} (${String(context.usedPercentage)}%)`,
    usage?.version == null ? null : formatVersion(usage.version),
  ].filter((measure) => measure !== null)
  return (
    <div className="session-info-sheet-summary">
      {parent === null ? null : (
        <a
          className="session-info-sheet-parent"
          href={`#${encodeURIComponent(parent.id)}`}
          aria-label={`Parent session: ${parentTitle}`}
          onClick={(event) => {
            event.preventDefault()
            onSelectSession(parent.id)
          }}
        >
          <span>Parent</span>
          <span>{parentTitle}</span>
          <span aria-hidden="true">▸</span>
        </a>
      )}
      <ConversationRepoLine
        session={session}
        worktreePathTooltipOpen={worktreePathTooltipOpen}
      />
      {usage === null ? null : (
        <div className="session-info-sheet-model">
          <span>
            {usage.model === null
              ? usage.engine
              : `${usage.engine} ${usage.model}`}
          </span>
          {usage.effort === null ? null : ` (${usage.effort})`}
        </div>
      )}
      {measures.length === 0 ? null : <div>{measures.join(' · ')}</div>}
    </div>
  )
}
