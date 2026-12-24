import { type AsyncAction, formatAsyncActionTime } from '#async-action-feedback'
import type { AsyncActionFeedbackValue } from '#async-action-feedback-context'
import { AsyncActionItem } from '#components/async-action-item'

export type ConversationActionHandlers = Pick<
  AsyncActionFeedbackValue,
  | 'retry'
  | 'closeWithWorktree'
  | 'discardChanges'
  | 'reviewDiscardAgain'
  | 'openInTerminal'
  | 'openActivity'
  | 'requestOpenDraft'
>

export function renderConversationAsyncActionItem({
  action,
  handlers,
}: {
  action: AsyncAction
  handlers: ConversationActionHandlers | undefined
}) {
  const time =
    action.kind === 'command'
      ? action.createdAt
      : action.kind === 'work_type' || action.kind === 'undelivered_message'
        ? undefined
        : action.completedAt
  return (
    <AsyncActionItem
      action={action}
      form="line"
      key={action.id}
      {...(time === undefined ? {} : { time: formatAsyncActionTime(time) })}
      {...(handlers === undefined
        ? {}
        : {
            onCloseKeepWorktree: () => {
              handlers.closeWithWorktree(action.id)
            },
            onDiscardChanges: () => {
              handlers.discardChanges(action.id)
            },
            onReviewDiscardAgain: () => {
              handlers.reviewDiscardAgain(action.id)
            },
            onOpenInTerminal: () => {
              handlers.openInTerminal(action.id)
            },
            onDetails: () => {
              handlers.openActivity(action.id)
            },
            onRetry: () => {
              handlers.retry(action.id)
            },
            onOpenDraft: () => {
              handlers.requestOpenDraft(action.id)
            },
          })}
    />
  )
}
