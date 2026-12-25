import { useConversationPaneComposer } from '#components/use-conversation-pane-composer'
import { useConversationPaneInput } from '#components/use-conversation-pane-input'
import type { Session, SessionActions, SkillSuggestion } from '#types'

type UseSessionReplyComposerOptions = {
  session: Session
  actions: SessionActions | null
  actionsSettled: boolean
  skills: readonly SkillSuggestion[] | undefined
  isMobile: boolean
  externalSending: boolean
  interruptPending: boolean
  onAction: (
    action: string,
    payload?: Record<string, unknown>,
  ) => Promise<boolean>
  onClearError: () => void
}

// The reply box of a session: its draft, attachments, sending, and dropping
// files on the pane around it.
export function useSessionReplyComposer({
  session,
  actions,
  actionsSettled,
  skills = [],
  isMobile,
  externalSending,
  interruptPending,
  onAction,
  onClearError,
}: UseSessionReplyComposerOptions) {
  const composer = useConversationPaneComposer({
    sessionId: session.id,
    messageEnabled: actions?.message !== false,
    externalSending,
    onAction,
  })
  // Also while only background tasks or subagents are left.
  const isWorking =
    session.activityStatus === 'working' ||
    session.waitingForBackgroundTasks === true
  const input = useConversationPaneInput({
    isMobile,
    canInterrupt: actions?.interrupt === true,
    interruptPending,
    onAction,
    onClearError,
    onPasteFiles: composer.onPasteFiles,
    updateDraft: composer.updateDraft,
    sendMessage: composer.sendMessage,
    canSendWhenIdle: isWorking,
  })

  return {
    draft: composer.draft,
    updateDraft: composer.updateDraft,
    storageAvailable: composer.storageAvailable,
    attachmentError: composer.error,
    isFileDragActive: input.isFileDragActive,
    dragHandlers: {
      onDragEnter: input.onDragEnter,
      onDragOver: input.onDragOver,
      onDragLeave: input.onDragLeave,
      onDrop: input.onDrop,
    },
    composerProps: {
      draft: composer.draft,
      actionsSettled,
      engine: session.engine,
      skills,
      disabled: actions?.message === false,
      isSending: composer.isSending,
      isProcessingAttachments: composer.isProcessingAttachments,
      isMobile,
      canInterrupt: actions?.interrupt === true,
      isInterrupting: input.isInterrupting || interruptPending,
      attachments: composer.attachments,
      onDraftChange: composer.updateDraft,
      onKeyDown: input.onComposerKeyDown,
      onPasteFiles: input.handlePasteFiles,
      onRemoveAttachment: composer.removeAttachment,
      onSend: () => {
        void composer.sendMessage()
      },
      onInterrupt: () => {
        input.interrupt()
      },
      restoreSignal: composer.restoreSignal,
      ...(isWorking
        ? {
            onSendWhenIdle: () => {
              void composer.sendMessage({ whenIdle: true })
            },
          }
        : {}),
    },
  }
}
