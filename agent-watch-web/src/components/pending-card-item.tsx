import { Button } from '@fohte/ui/button'

import type {
  CommandOutputRefresh,
  CommandOutputStart,
} from '#components/command-result-message'
import { ConversationMessageRow } from '#components/conversation-message-row'
import { MarkdownCommandContextProvider } from '#components/markdown-command-context'
import { PendingTitle, PendingTitleScope } from '#components/pending-card-title'
import {
  cardMessage,
  kindOf,
  laterNoteOf,
  type PendingItem,
  type PendingReview,
  senderOf,
} from '#components/pending-cards-model'
import type { PermissionRequestIdentity } from '#components/permission-card'
import { useSessionElapsedStartedAt } from '#components/session-elapsed-context'
import type { Session, SessionActions } from '#types'
import { useLiveElapsedOffsetSeconds } from '#use-live-elapsed-offset-seconds'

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

export function PendingCardItem({
  item,
  count,
  session,
  isMobile,
  actions,
  actionsReady,
  onBack,
  onOpenCrit,
  onAction,
  onSelectSession,
  onCommandExecuted,
  onCommandStarted,
}: {
  item: PendingItem
  // How many items the list holds, this one included.
  count: number
  session: Session
  isMobile: boolean
  actions: SessionActions | null
  actionsReady: boolean
  onBack: () => void
  onOpenCrit: (review: PendingReview) => void
  onAction: (
    action: string,
    payload?: Record<string, unknown>,
    permissionIdentity?: PermissionRequestIdentity,
    targetSessionId?: string,
  ) => Promise<boolean>
  onSelectSession: (id: string) => void
  onCommandExecuted?: CommandOutputRefresh
  onCommandStarted?: CommandOutputStart
}) {
  const sender = senderOf(item)
  const note = laterNoteOf(item)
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
    <div className="pending-card-item">
      <PendingTitleScope item={item} excerptClassName="pending-card-excerpt">
        <div className="pending-card-item-top">
          {count > 1 ? (
            <Button
              type="button"
              variant="plain"
              className="pending-cards-back"
              onClick={onBack}
            >
              <span aria-hidden="true">←</span> All {String(count)}
            </Button>
          ) : null}
          <div className="pending-card-item-head">
            <span className="pending-card-row-kind">{kindOf(item)}</span>
            <div className="pending-card-item-heading">
              <strong>
                <PendingTitle item={item} as="link" />
              </strong>
              {sender.own ? null : (
                <a
                  className="pending-card-item-from"
                  href={`#${encodeURIComponent(sender.id)}`}
                  onClick={(event) => {
                    event.preventDefault()
                    onSelectSession(sender.id)
                  }}
                >
                  <span>{`From ${sender.title}`}</span>
                  <span aria-hidden="true">↗</span>
                </a>
              )}
              {note === '' ? null : (
                <span className="pending-card-item-later">{note}</span>
              )}
            </div>
          </div>
        </div>
        {item.kind === 'review' ? (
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
          <div className="pending-card-body">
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
        )}
      </PendingTitleScope>
    </div>
  )
}
