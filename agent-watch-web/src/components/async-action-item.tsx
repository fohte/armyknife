import '#components/async-action-item.css'

import {
  AlertCircle,
  Ban,
  Check,
  Clock3,
  Diff,
  LoaderCircle,
  Trash2,
  X,
} from 'lucide-react'

import { formatCloseFailureSummary } from '#async-action-close-summary'
import { type AsyncAction } from '#async-action-feedback'
import { AsyncActionCommandControls } from '#components/async-action-command-controls'
import { copyAsyncAction } from '#components/async-action-item-copy'
import { AsyncActionItemUntilDone } from '#components/async-action-item-until-done'
import { AsyncActionResultLink } from '#components/async-action-result-link'
import { CloseChecksList } from '#components/close-checks-list'
import { canDiscardWorktrees } from '#session-operation-types'

type AsyncActionItemProps = {
  action: AsyncAction
  form: 'toast' | 'row' | 'line'
  time?: string
  onRetry?: () => void
  onDetails?: () => void
  onDismiss?: () => void
  onCloseKeepWorktree?: () => void
  onDiscardChanges?: () => void
  onReviewDiscardAgain?: () => void
  onOpenInTerminal?: () => void
  onShowOutput?: () => void
  onCancel?: () => void
  onOpenSession?: () => void
  onCompareDraftConflict?: () => void
  onOpenDraft?: () => void
}

function isUntilDoneAction(
  action: AsyncAction,
): action is AsyncAction & { kind: 'until_done' } {
  return action.kind === 'until_done'
}

export function AsyncActionItem({
  action,
  form,
  time,
  onRetry,
  onDetails,
  onDismiss,
  onCloseKeepWorktree,
  onDiscardChanges,
  onReviewDiscardAgain,
  onOpenInTerminal,
  onShowOutput,
  onCancel,
  onOpenSession,
  onCompareDraftConflict,
  onOpenDraft,
}: AsyncActionItemProps) {
  const text = copyAsyncAction(action)
  const changesRequested = action.changesRequested === true
  const Icon = changesRequested
    ? Diff
    : action.status === 'cancelledCommand'
      ? Ban
      : text.icon === 'running'
        ? LoaderCircle
        : text.icon === 'success'
          ? Check
          : text.icon === 'queued'
            ? Clock3
            : text.icon === 'failure'
              ? AlertCircle
              : Check
  const isFailure = text.icon === 'failure'
  const isRunning = text.icon === 'running'
  const isQueue = text.icon === 'queued'
  const label = form === 'line' ? (text.line ?? text.title) : text.title
  const hasCloseChecks =
    (action.kind === 'close' || action.kind === 'discard') &&
    action.checks !== undefined
  const closeFailedWithChecks =
    action.kind === 'close' && action.status === 'closeFailed' && hasCloseChecks
  const canDiscard =
    closeFailedWithChecks &&
    action.discardable === true &&
    action.checks !== undefined &&
    canDiscardWorktrees(action.checks)
  const showDiscardControls = closeFailedWithChecks && canDiscard
  const discardChanged =
    action.kind === 'discard' && action.status === 'deleteChanged'
  const discardBlocked =
    action.kind === 'discard' && action.status === 'deleteBlocked'
  const discardFailed =
    action.kind === 'discard' && action.status === 'deleteFailed'
  const canRetry =
    action.kind !== 'rewind' &&
    action.kind !== 'until_done' &&
    action.status !== 'prConflict' &&
    action.status !== 'draftConflict' &&
    action.status !== 'editorUnsaved' &&
    action.status !== 'editorUnresponsive' &&
    action.retryable !== false
  const canShowCommandOutput =
    action.kind === 'command' && action.status === 'commandFailed'
  const closeSummary =
    action.kind === 'close' &&
    action.status === 'closeFailed' &&
    action.checks !== undefined
      ? formatCloseFailureSummary(action.checks)
      : undefined
  const launchInitialMessage = action.initialMessage?.split(/\r?\n/u)[0]
  return (
    <div
      className={`async-action-item async-action-item--${form} async-action-item--${text.icon}${hasCloseChecks ? ' has-close-worktree' : ''}`}
      role={
        isFailure
          ? 'alert'
          : form === 'line' || form === 'toast'
            ? 'status'
            : undefined
      }
    >
      <Icon
        className={
          isRunning
            ? 'async-action-spinner'
            : changesRequested
              ? 'async-action-changes-requested'
              : undefined
        }
        aria-hidden="true"
        size={form === 'line' ? 13 : form === 'row' ? 14 : 15}
      />
      <div className="async-action-item-content">
        {isUntilDoneAction(action) && form !== 'line' ? (
          <AsyncActionItemUntilDone
            action={action}
            form={form}
            onOpenSession={onOpenSession}
            onDetails={onDetails}
          />
        ) : (
          <strong>
            {label}
            {action.result === undefined ? null : (
              <>
                {' '}
                <AsyncActionResultLink result={action.result} />
              </>
            )}
          </strong>
        )}
        {form !== 'line' &&
        action.kind !== 'command' &&
        action.kind !== 'until_done' &&
        action.kind !== 'restart_all' &&
        action.kind !== 'cancel_all_restarts' ? (
          action.kind === 'launch' ? null : (
            <span className="async-action-session">{action.sessionTitle}</span>
          )
        ) : null}
        {action.kind === 'launch' && form !== 'line' ? (
          <>
            {launchInitialMessage !== undefined &&
            launchInitialMessage.length > 0 ? (
              <span className="async-action-launch-message">
                {launchInitialMessage}
              </span>
            ) : null}
            {action.repo !== undefined && action.repo.length > 0 ? (
              <code className="async-action-launch-repo">{action.repo}</code>
            ) : null}
          </>
        ) : null}
        {action.kind === 'command' && form !== 'line' ? (
          <code className="async-action-command">{action.command}</code>
        ) : null}
        {action.kind !== 'until_done' && action.message !== undefined ? (
          <span>{action.message}</span>
        ) : null}
        {action.notes?.map(({ tone, text }) => (
          <span key={tone + text} className={`async-action-note--${tone}`}>
            {text}
          </span>
        ))}
        {closeSummary !== undefined && form !== 'row' ? (
          <span className="async-action-close-summary">{closeSummary}</span>
        ) : action.kind !== 'until_done' &&
          action.error !== undefined &&
          (!hasCloseChecks || action.status === 'deleteFailed') ? (
          <span className="async-action-error">{action.error}</span>
        ) : null}
        {form === 'row' &&
        action.kind === 'close' &&
        action.status === 'closeFailed' &&
        action.checks !== undefined ? (
          <CloseChecksList checks={action.checks} />
        ) : null}
        {action.kind === 'command' && form !== 'line' ? (
          <AsyncActionCommandControls
            status={action.status}
            onCancel={onCancel}
            onShowOutput={onShowOutput}
          />
        ) : null}
        {(action.status === 'prConflict' ||
          action.status === 'draftConflict') &&
        form === 'toast' ? (
          <div className="async-action-controls">
            <button type="button" onClick={onCompareDraftConflict}>
              Compare
            </button>
          </div>
        ) : null}
        {action.status === 'editorUnresponsive' ? (
          <div className="async-action-controls async-action-controls--open-draft">
            <button type="button" onClick={onOpenDraft}>
              Open draft
            </button>
          </div>
        ) : null}
        {showDiscardControls && form !== 'line' ? (
          <>
            <span className="async-action-control-caption">Close anyway</span>
            <div className="async-action-controls async-action-controls--close-options">
              <button
                type="button"
                aria-label="Close and keep worktree"
                onClick={onCloseKeepWorktree}
              >
                Keep worktree
              </button>
              <button
                className="async-action-discard"
                type="button"
                aria-haspopup="dialog"
                aria-label="Discard changes and close…"
                onClick={() => onDiscardChanges?.()}
              >
                <Trash2 aria-hidden="true" size={13} />
                Discard changes…
              </button>
            </div>
            <div className="async-action-controls async-action-controls--close-secondary">
              {canRetry ? (
                <button type="button" onClick={onRetry}>
                  Retry
                </button>
              ) : null}
              <button
                type="button"
                aria-label={form === 'row' ? undefined : 'Details in Activity'}
                onClick={form === 'row' ? onOpenInTerminal : onDetails}
              >
                {form === 'row' ? 'Open in terminal' : 'Details'}
              </button>
            </div>
          </>
        ) : null}
        {showDiscardControls && form === 'line' ? (
          <>
            <span className="async-action-control-caption">Close anyway</span>
            <div className="async-action-controls async-action-controls--close-options">
              <button
                type="button"
                aria-label="Close and keep worktree"
                onClick={onCloseKeepWorktree}
              >
                Keep worktree
              </button>
              <button
                className="async-action-discard"
                type="button"
                aria-haspopup="dialog"
                aria-label="Discard changes and close…"
                onClick={() => onDiscardChanges?.()}
              >
                <Trash2 aria-hidden="true" size={13} />
                Discard changes…
              </button>
            </div>
            <div className="async-action-controls async-action-controls--close-secondary">
              {canRetry ? (
                <button type="button" onClick={onRetry}>
                  Retry
                </button>
              ) : null}
              <button
                type="button"
                aria-label="Details in Activity"
                onClick={onDetails}
              >
                Details
              </button>
            </div>
          </>
        ) : null}
        {isFailure &&
        !canShowCommandOutput &&
        form === 'toast' &&
        !showDiscardControls &&
        (discardChanged || discardBlocked || discardFailed) ? (
          <div className="async-action-controls async-action-controls--discard">
            {discardChanged ? (
              <>
                <button type="button" onClick={onReviewDiscardAgain}>
                  Review again
                </button>
                <button type="button" onClick={onCloseKeepWorktree}>
                  Close and keep worktree
                </button>
              </>
            ) : discardBlocked ? (
              <>
                <button type="button" onClick={onRetry}>
                  Retry
                </button>
                <button
                  className="async-action-open-terminal"
                  type="button"
                  onClick={onOpenInTerminal}
                >
                  Open in terminal
                </button>
              </>
            ) : (
              <>
                <button type="button" onClick={onRetry}>
                  Retry
                </button>
                <button type="button" onClick={onDetails}>
                  Details
                </button>
              </>
            )}
          </div>
        ) : null}
        {isFailure &&
        !canShowCommandOutput &&
        form === 'toast' &&
        !showDiscardControls &&
        !discardChanged &&
        !discardBlocked &&
        !discardFailed &&
        (canRetry || hasCloseChecks) ? (
          <div className="async-action-controls">
            {hasCloseChecks ? (
              <button type="button" onClick={onCloseKeepWorktree}>
                Close and keep worktree
              </button>
            ) : null}
            {canRetry ? (
              <button type="button" onClick={onRetry}>
                Retry
              </button>
            ) : null}
            {action.kind === 'merge' ||
            action.kind === 'launch' ||
            hasCloseChecks ? (
              <button type="button" onClick={onDetails}>
                Details
              </button>
            ) : null}
          </div>
        ) : null}
        {action.kind === 'launch' &&
        action.status === 'launched' &&
        form !== 'line' &&
        onOpenSession !== undefined ? (
          <div className="async-action-controls">
            <button type="button" onClick={onOpenSession}>
              Open
            </button>
          </div>
        ) : null}
        {isFailure &&
        !canShowCommandOutput &&
        form === 'row' &&
        !showDiscardControls &&
        (discardChanged || discardBlocked || discardFailed) ? (
          <div className="async-action-controls async-action-controls--discard">
            {discardChanged ? (
              <>
                <button type="button" onClick={onReviewDiscardAgain}>
                  Review again
                </button>
                <button type="button" onClick={onCloseKeepWorktree}>
                  Close and keep worktree
                </button>
              </>
            ) : discardBlocked ? (
              <>
                <button type="button" onClick={onRetry}>
                  Retry
                </button>
                <button
                  className="async-action-open-terminal"
                  type="button"
                  onClick={onOpenInTerminal}
                >
                  Open in terminal
                </button>
                <button type="button" onClick={onCloseKeepWorktree}>
                  Close and keep worktree
                </button>
              </>
            ) : (
              <button type="button" onClick={onRetry}>
                Retry
              </button>
            )}
          </div>
        ) : null}
        {isFailure &&
        !canShowCommandOutput &&
        form === 'row' &&
        !showDiscardControls &&
        !discardChanged &&
        !discardBlocked &&
        !discardFailed &&
        (canRetry || hasCloseChecks) ? (
          <div className="async-action-controls">
            {hasCloseChecks ? (
              <button type="button" onClick={onCloseKeepWorktree}>
                Close and keep worktree
              </button>
            ) : null}
            {canRetry ? (
              <button type="button" onClick={onRetry}>
                Retry
              </button>
            ) : null}
            {hasCloseChecks ? (
              <button
                className="async-action-open-terminal"
                type="button"
                onClick={onOpenInTerminal}
              >
                Open in terminal
              </button>
            ) : null}
          </div>
        ) : null}
        {isFailure &&
        !canShowCommandOutput &&
        form === 'line' &&
        !showDiscardControls &&
        (discardChanged || discardBlocked || discardFailed) ? (
          <div className="async-action-controls async-action-controls--discard">
            {discardChanged ? (
              <>
                <button type="button" onClick={onReviewDiscardAgain}>
                  Review again
                </button>
                <button type="button" onClick={onCloseKeepWorktree}>
                  Close and keep worktree
                </button>
              </>
            ) : (
              <button type="button" onClick={onRetry}>
                Retry
              </button>
            )}
          </div>
        ) : null}
        {isFailure &&
        !canShowCommandOutput &&
        form === 'line' &&
        !showDiscardControls &&
        !discardChanged &&
        !discardBlocked &&
        !discardFailed &&
        (canRetry || hasCloseChecks) ? (
          <div className="async-action-controls">
            {hasCloseChecks ? (
              <button type="button" onClick={onCloseKeepWorktree}>
                Close and keep worktree
              </button>
            ) : null}
            {canRetry ? (
              <button
                className="async-action-line-retry"
                type="button"
                onClick={onRetry}
              >
                Retry
              </button>
            ) : null}
          </div>
        ) : null}
      </div>
      {form === 'toast' ? (
        <button
          className="async-action-dismiss"
          type="button"
          aria-label="Dismiss"
          onClick={onDismiss}
        >
          <X aria-hidden="true" size={14} />
        </button>
      ) : null}
      {isQueue ? (
        <span className="async-action-timer" aria-hidden="true" />
      ) : null}
      {(form === 'row' || form === 'line') && time !== undefined ? (
        <time className="async-action-item-time">
          {form === 'line' ? ` · ${time}` : time}
        </time>
      ) : null}
    </div>
  )
}
