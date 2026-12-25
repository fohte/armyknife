import '#components/conversation-pane.css'
import '#components/conversation-pane-view.css'
import '#components/pending-cards.css'
import '#components/mobile-conversation-layout.css'
import '#components/inbox-item-pane.css'
import '#components/conversation-keyboard.css'

import { Button } from '@fohte/ui/button'
import {
  type ComponentProps,
  type MouseEvent,
  type ReactNode,
  type Ref,
  useRef,
} from 'react'

import { ConversationMessageRow } from '#components/conversation-message-row'
import { FileDropIndicator } from '#components/file-drop-indicator'
import { FileReferenceScope } from '#components/file-reference-scope'
import { InboxItemAge } from '#components/inbox-item-age'
import type { InboxItemContent } from '#components/inbox-item-content'
import { MarkdownCommandContextProvider } from '#components/markdown-command-context'
import { MarkdownMessage } from '#components/markdown-message'
import { ReferenceWriter } from '#components/markdown-reference-links'
import type { PendingPermissionActions } from '#components/permission-card'
import { pullRequestUrl } from '#components/session-pull-request-list'
import { SettledBand } from '#components/settled-band'
import { SettledCardContext } from '#components/settled-card-context'
import type { SettledOutcome } from '#components/settled-outcome'
import type { ConversationKeyboard } from '#components/use-conversation-keyboard'
import {
  keepFieldFocused,
  useRevealedField,
} from '#components/use-pending-cards-layout'
import { WaitingDuration } from '#components/waiting-duration'
import {
  type InboxItem,
  inboxItemTitle,
  inboxItemWaitingSince,
  inboxKindLabel,
} from '#inbox-items'
import { useFocusedTextField } from '#mobile-layout'
import type { ChatItem } from '#types'

type RowProps = ComponentProps<typeof ConversationMessageRow>

export type InboxItemPaneViewProps = {
  item: InboxItem
  // Goes back to the list. Set only on a phone, so it also selects the layout.
  onBack?: (() => void) | undefined
  notice?: ReactNode
  // Where the item is in the list. An item that has left the list keeps being
  // shown without it.
  position: { number: number; total: number } | null
  onPrevious?: (() => void) | undefined
  onNext?: (() => void) | undefined
  onOpenConversation: () => void
  onOpenReview: (tabId: 'crit' | 'review-document') => void
  content: InboxItemContent
  // Set once nothing is left to answer, while the item is still shown.
  settled?: SettledOutcome | null
  // What merges the pull request of a `Merge` item.
  merge?: ReactNode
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
  // Stands above the reply box and its divider.
  restartBand?: ReactNode
  // The reply box, or what takes its place.
  footer: ReactNode
  // Stands for the focused phone field, for states that need the keyboard up.
  defaultTypingIn?: ConversationKeyboard
  fileDropActive?: boolean
  dragHandlers?: Pick<
    ComponentProps<'section'>,
    'onDragEnter' | 'onDragOver' | 'onDragLeave' | 'onDrop'
  >
}

export function InboxItemPaneView({
  item,
  onBack,
  notice,
  position,
  onPrevious,
  onNext,
  onOpenConversation,
  onOpenReview,
  content,
  settled = null,
  merge,
  loading = false,
  cardProps,
  pendingPermissionActions = {},
  titleRef,
  restartBand,
  footer,
  defaultTypingIn,
  fileDropActive = false,
  dragHandlers = {},
}: InboxItemPaneViewProps) {
  const { session, waiting, pullRequest } = item
  const title = inboxItemTitle(item)
  const repository = session.repo.trim()
  const isError = waiting.kind === 'Error'
  const isMobile = onBack !== undefined
  const scrollRef = useRef<HTMLDivElement>(null)
  const footerRef = useRef<HTMLDivElement>(null)
  const focused = useFocusedTextField(
    isMobile,
    (field): ConversationKeyboard | null => {
      if (footerRef.current?.contains(field) === true) return 'reply'
      return scrollRef.current?.contains(field) === true ? 'card' : null
    },
  )
  const keyboard = defaultTypingIn ?? focused
  useRevealedField(scrollRef, keyboard === 'card')

  // A press that closed the keyboard would bring the hidden rows back and move
  // what is being pressed. Some parts of a card are clickable without being
  // controls.
  const keepKeyboard = (event: MouseEvent) => {
    // While replying, a press on plain text still closes the keyboard.
    if (
      keyboard === 'card' ||
      (event.target instanceof Element &&
        event.target.closest(
          'a, button, summary, label, input, .chat-proposal-option, .chat-question-choice-description',
        ) !== null)
    ) {
      keepFieldFocused(event)
    }
  }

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
        isMobile={isMobile}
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
      data-mobile={isMobile ? 'true' : undefined}
      data-keyboard={keyboard ?? undefined}
      data-settled={settled === null ? undefined : 'true'}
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
        {onBack === undefined ? null : (
          <Button
            type="button"
            variant="plain"
            className="inbox-item-pane-back"
            aria-label="Back to Inbox"
            onClick={onBack}
          >
            ‹
          </Button>
        )}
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
      {notice}
      {/* A card keeps its own state, which the next item must not inherit. */}
      <div
        className="inbox-item-pane-scroll"
        key={item.key}
        ref={scrollRef}
        onMouseDown={keyboard === null ? undefined : keepKeyboard}
      >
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
          <SettledCardContext.Provider value={settled?.card ?? null}>
            {waiting.kind === 'Review' ? (
              <div className="pending-card-body">
                <WaitingDuration session={session} />
                <Button
                  type="button"
                  variant="solid"
                  className="pending-card-review-open"
                  disabled={settled !== null}
                  onClick={() => {
                    onOpenReview(
                      waiting.document === undefined
                        ? 'crit'
                        : 'review-document',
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
          </SettledCardContext.Provider>
          {merge}
          {loading ? (
            <p className="conversation-status">Loading conversation…</p>
          ) : null}
          <div
            className={`inbox-item-pane-links${waiting.kind === 'Merge' ? ' is-merge' : ''}`}
          >
            {pullRequest === undefined ? null : (
              <a
                className="inbox-item-pane-link"
                href={pullRequestUrl(pullRequest, session.repo)}
                target="_blank"
                rel="noreferrer"
              >
                Open PR <span aria-hidden="true">↗</span>
              </a>
            )}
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
      {restartBand}
      {settled === null ? null : <SettledBand outcome={settled} />}
      <div className="inbox-item-pane-footer" ref={footerRef}>
        {footer}
      </div>
    </section>
  )
}
