import { Button } from '@fohte/ui/button'

import type {
  CommandOutputRefresh,
  CommandOutputStart,
} from '#components/command-result-message'
import { ConversationMessageRow } from '#components/conversation-message-row'
import { MarkdownCommandContextProvider } from '#components/markdown-command-context'
import {
  cardMessage,
  isLater,
  kindOf,
  type PendingGroup,
  type PendingItem,
  type PendingReview,
  titleOf,
} from '#components/pending-cards-model'
import type { PermissionRequestIdentity } from '#components/permission-card'
import { useSessionElapsedStartedAt } from '#components/session-elapsed-context'
import type { Session, SessionActions } from '#types'
import { useLiveElapsedOffsetSeconds } from '#use-live-elapsed-offset-seconds'

type RowSharedProps = {
  session: Session
  isMobile: boolean
  actions: SessionActions | null
  actionsReady: boolean
  onSelectRow: (key: string) => void
  onOpenCrit: (review: PendingReview) => void
  // The key of the row whose text field has focus.
  onEditingChange: (key: string | null) => void
  onAction: (
    action: string,
    payload?: Record<string, unknown>,
    permissionIdentity?: PermissionRequestIdentity,
    targetSessionId?: string,
  ) => Promise<boolean>
  onSelectSession: (id: string) => void
  onCommandExecuted?: CommandOutputRefresh
  onCommandStarted?: CommandOutputStart
}

type PendingCardGroupsProps = RowSharedProps & {
  groups: readonly PendingGroup[]
  expandedKey: string | null | undefined
  requestedKey: string | null
  requestedRowRef: (row: HTMLDivElement | null) => void
}

const TEXT_FIELDS = 'textarea, [contenteditable="true"]'

function isTextField(target: EventTarget | null): target is HTMLElement {
  return target instanceof HTMLElement && target.matches(TEXT_FIELDS)
}

function WaitingDuration({ session }: { session: Session }) {
  const startedAt = useSessionElapsedStartedAt(session.id)
  const seconds =
    session.elapsedSeconds + useLiveElapsedOffsetSeconds(startedAt)
  const minutes = Math.max(1, Math.floor(seconds / 60))
  const duration =
    minutes < 60
      ? `${String(minutes)} 分前から待っています。`
      : `${String(Math.floor(minutes / 60))} 時間前から待っています。`
  return <div className="pending-card-waiting">{duration}</div>
}

function PendingCardRow({
  item,
  expanded,
  rowRef,
  session,
  isMobile,
  actions,
  actionsReady,
  onSelectRow,
  onOpenCrit,
  onEditingChange,
  onAction,
  onSelectSession,
  onCommandExecuted,
  onCommandStarted,
}: RowSharedProps & {
  item: PendingItem
  expanded: boolean
  rowRef: ((row: HTMLDivElement | null) => void) | null
}) {
  const sub = isLater(item)
    ? `later${item.kind === 'card' && item.card.item.type === 'todo' && item.card.item.addedFolded === true ? ' · set by the session' : ''}`
    : ''
  const cardRow =
    item.kind === 'card' ? (
      <ConversationMessageRow
        actions={actions}
        actionsReady={actionsReady}
        cardPresentation="pending"
        isMobile={isMobile}
        message={cardMessage(item.card)}
        {...(item.card.imageSources === undefined
          ? {}
          : { imageSources: item.card.imageSources })}
        pendingAction={null}
        openInTerminalStatus={null}
        onAction={onAction}
        onOpenInTerminal={() => undefined}
        onSelectSession={onSelectSession}
        sessionEngine={session.engine}
        sessionId={item.card.sessionId}
        now={new Date()}
      />
    ) : null
  return (
    <div className="pending-card-row" ref={rowRef}>
      <Button
        type="button"
        variant="plain"
        className="pending-card-row-trigger"
        aria-expanded={expanded}
        onClick={() => {
          onSelectRow(item.key)
        }}
      >
        <span className="pending-card-row-content">
          <span className="pending-card-row-kind">{kindOf(item)}</span>
          <span className="pending-card-row-heading">
            <strong>{titleOf(item)}</strong>
            {sub === '' ? null : <span>{sub}</span>}
          </span>
          <span className="pending-card-row-chevron" aria-hidden="true">
            {expanded ? '▾' : '▸'}
          </span>
        </span>
      </Button>
      {expanded ? (
        item.kind === 'review' ? (
          <div className="pending-card-body">
            <WaitingDuration session={item.review.session} />
            <Button
              type="button"
              variant="solid"
              className="pending-card-review-open"
              onClick={() => {
                onOpenCrit(item.review)
              }}
            >
              Review in crit →
            </Button>
          </div>
        ) : (
          <div
            className="pending-card-body"
            onFocusCapture={(event) => {
              if (isTextField(event.target)) onEditingChange(item.key)
            }}
            onBlurCapture={(event) => {
              if (
                isTextField(event.target) &&
                !(
                  isTextField(event.relatedTarget) &&
                  event.currentTarget.contains(event.relatedTarget)
                )
              ) {
                onEditingChange(null)
              }
            }}
          >
            {item.card.own === true ? (
              <MarkdownCommandContextProvider
                sessionId={item.card.sessionId}
                sessionTitle={item.card.sessionTitle}
                {...(onCommandExecuted === undefined
                  ? {}
                  : { onCommandExecuted })}
                {...(onCommandStarted === undefined
                  ? {}
                  : { onCommandStarted })}
              >
                {cardRow}
              </MarkdownCommandContextProvider>
            ) : (
              cardRow
            )}
          </div>
        )
      ) : null}
    </div>
  )
}

export function PendingCardGroups({
  groups,
  expandedKey,
  requestedKey,
  requestedRowRef,
  ...rowProps
}: PendingCardGroupsProps) {
  return groups.map((group) => (
    <section
      key={group.id}
      className="pending-cards-group"
      aria-label={group.own ? 'This session' : group.title}
    >
      {group.own ? (
        groups.length === 1 ? null : (
          <h3 className="pending-cards-group-own">This session</h3>
        )
      ) : (
        <a
          className="pending-cards-group-link"
          href={`#${encodeURIComponent(group.id)}`}
          onClick={(event) => {
            event.preventDefault()
            rowProps.onSelectSession(group.id)
          }}
        >
          <span className="pending-cards-group-title">{group.title}</span>
          <span className="pending-cards-group-arrow" aria-hidden="true">
            ↗
          </span>
        </a>
      )}
      {group.items.map((item) => (
        <PendingCardRow
          {...rowProps}
          key={item.key}
          item={item}
          expanded={item.key === expandedKey}
          rowRef={
            item.key === expandedKey && item.key === requestedKey
              ? requestedRowRef
              : null
          }
        />
      ))}
    </section>
  ))
}
