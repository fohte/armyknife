import '#components/conversation-pane.css'
import '#components/conversation-pane-view.css'
import '#components/pending-cards.css'
import '#components/inbox-item-pane.css'

import { Button } from '@fohte/ui/button'
import type { ComponentProps, ReactNode, Ref } from 'react'

import { ConversationMessageRow } from '#components/conversation-message-row'
import { FileDropIndicator } from '#components/file-drop-indicator'
import { FileReferenceScope } from '#components/file-reference-scope'
import { InboxItemAge } from '#components/inbox-item-age'
import type { InboxItemContent } from '#components/inbox-item-content'
import { MarkdownCommandContextProvider } from '#components/markdown-command-context'
import { MarkdownMessage } from '#components/markdown-message'
import { ReferenceWriter } from '#components/markdown-reference-links'
import type { PendingPermissionActions } from '#components/permission-card'
import { WaitingDuration } from '#components/waiting-duration'
import {
  type InboxItem,
  inboxItemTitle,
  inboxItemWaitingSince,
  inboxKindLabel,
} from '#inbox-items'
import type { ChatItem } from '#types'

type RowProps = ComponentProps<typeof ConversationMessageRow>

export type InboxItemPaneViewProps = {
  item: InboxItem
  // Where the item is in the list. An item that has left the list keeps being
  // shown without it.
  position: { number: number; total: number } | null
  onPrevious?: (() => void) | undefined
  onNext?: (() => void) | undefined
  onOpenConversation: () => void
  onOpenReview: (tabId: 'crit' | 'review-document') => void
  content: InboxItemContent
  loading?: boolean
  cardProps: Pick<
    RowProps,
    | 'actions'
    | 'actionsReady'
    | 'openInTerminalStatus'
    | 'onAction'
    | 'onOpenInTerminal'
    | 'onSelectSession'
    | 'onCommandExecuted'
    | 'onCommandStarted'
  >
  pendingPermissionActions?: PendingPermissionActions
  titleRef?: Ref<HTMLHeadingElement>
  // The reply box, or what takes its place.
  footer: ReactNode
  fileDropActive?: boolean
  dragHandlers?: Pick<
    ComponentProps<'section'>,
    'onDragEnter' | 'onDragOver' | 'onDragLeave' | 'onDrop'
  >
}

export function InboxItemPaneView({
  item,
  position,
  onPrevious,
  onNext,
  onOpenConversation,
  onOpenReview,
  content,
  loading = false,
  cardProps,
  pendingPermissionActions = {},
  titleRef,
  footer,
  fileDropActive = false,
  dragHandlers = {},
}: InboxItemPaneViewProps) {
  const { session, waiting } = item
  const title = inboxItemTitle(item)
  const repository = session.repo.trim()
  const isError = waiting.kind === 'Error'

  const row = (
    message: ChatItem,
    imageSources: Readonly<Record<string, string | null>> | undefined,
    extra: Partial<RowProps> = {},
  ) => (
    <MarkdownCommandContextProvider
      sessionId={session.id}
      sessionTitle={session.title}
      {...(cardProps.onCommandExecuted === undefined
        ? {}
        : { onCommandExecuted: cardProps.onCommandExecuted })}
      {...(cardProps.onCommandStarted === undefined
        ? {}
        : { onCommandStarted: cardProps.onCommandStarted })}
    >
      <ConversationMessageRow
        {...cardProps}
        {...extra}
        isMobile={false}
        message={message}
        {...(imageSources === undefined ? {} : { imageSources })}
        pendingAction={
          message.type === 'permission' && message.requestId !== undefined
            ? (pendingPermissionActions[message.requestId] ?? null)
            : null
        }
        sessionEngine={session.engine}
        sessionId={session.id}
      />
    </MarkdownCommandContextProvider>
  )

  const latestReply =
    content.latestReply === null ? null : (
      <section className="inbox-item-pane-reply">
        <h3>Latest reply</h3>
        {row(content.latestReply.message, content.latestReply.imageSources)}
      </section>
    )

  return (
    <section
      className="conversation-pane inbox-item-pane"
      aria-label={title}
      {...dragHandlers}
    >
      {fileDropActive ? (
        <FileDropIndicator
          className="conversation-drop-target"
          label="Drop images to attach"
          variant="conversation"
        />
      ) : null}
      <header className="inbox-item-pane-header">
        {position === null ? null : (
          <span>
            {position.number} of {position.total}
          </span>
        )}
        <span className="inbox-item-pane-moves">
          <Button
            type="button"
            variant="plain"
            aria-label="Previous item"
            disabled={onPrevious === undefined}
            onClick={onPrevious}
          >
            ↑
          </Button>
          <Button
            type="button"
            variant="plain"
            aria-label="Next item"
            disabled={onNext === undefined}
            onClick={onNext}
          >
            ↓
          </Button>
        </span>
      </header>
      {/* A card keeps its own state, which the next item must not inherit. */}
      <div className="inbox-item-pane-scroll" key={item.key}>
        <div className={`inbox-item-pane-body${isError ? ' is-error' : ''}`}>
          <ReferenceWriter.Provider value={session.id}>
            <FileReferenceScope
              sessionId={session.id}
              excerptClassName="inbox-item-pane-excerpt"
            >
              <div className="inbox-item-pane-head">
                <div className="inbox-item-pane-kind">
                  {inboxKindLabel(waiting.kind)}
                </div>
                <h2 ref={titleRef} tabIndex={-1}>
                  <MarkdownMessage asTitle="link">{title}</MarkdownMessage>
                </h2>
                <div className="inbox-item-pane-meta">
                  {session.title}
                  {repository === '' ? null : (
                    <>
                      {' · '}
                      <span className="inbox-item-pane-repo">{repository}</span>
                    </>
                  )}
                  {' · '}
                  <InboxItemAge since={inboxItemWaitingSince(item)} />
                </div>
              </div>
            </FileReferenceScope>
          </ReferenceWriter.Provider>
          {isError ? latestReply : null}
          {waiting.kind === 'Review' ? (
            <div className="pending-card-body">
              <WaitingDuration session={session} />
              <Button
                type="button"
                variant="solid"
                className="pending-card-review-open"
                onClick={() => {
                  onOpenReview(
                    waiting.document === undefined ? 'crit' : 'review-document',
                  )
                }}
              >
                {waiting.document === undefined
                  ? 'Review in crit →'
                  : 'Open drafts →'}
              </Button>
            </div>
          ) : content.card === null ? null : content.card.message.type ===
              'proposal' || content.card.message.type === 'todo' ? (
            <div className="pending-card-body">
              {row(content.card.message, content.card.imageSources, {
                cardPresentation: 'pending',
              })}
            </div>
          ) : (
            <div className="inbox-item-pane-card">
              {row(content.card.message, content.card.imageSources, {
                titleAbove: title,
              })}
            </div>
          )}
          {loading ? (
            <p className="conversation-status">Loading conversation…</p>
          ) : null}
          <div className="inbox-item-pane-links">
            <Button
              type="button"
              variant="plain"
              className="inbox-item-pane-link"
              onClick={onOpenConversation}
            >
              Open conversation <span aria-hidden="true">↗</span>
            </Button>
          </div>
          {isError ? null : latestReply}
        </div>
      </div>
      <div className="inbox-item-pane-footer">{footer}</div>
    </section>
  )
}
