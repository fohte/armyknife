import { memo } from 'react'

import {
  type ConversationMessageRowProps,
  renderConversationMessage,
} from '#components/conversation-message'

function areConversationMessagePropsEqual(
  previous: ConversationMessageRowProps,
  next: ConversationMessageRowProps,
): boolean {
  if (
    previous.message !== next.message ||
    previous.imageSources !== next.imageSources ||
    previous.isMobile !== next.isMobile ||
    previous.now !== next.now
  ) {
    return false
  }

  switch (previous.message.type) {
    case 'user':
    case 'queued_user':
    case 'user_with_content':
      return (
        previous.conversationIndex === next.conversationIndex &&
        previous.actions?.rewind === next.actions?.rewind &&
        previous.undeliveredState === next.undeliveredState &&
        previous.undeliveredCount === next.undeliveredCount &&
        previous.undeliveredPending === next.undeliveredPending &&
        previous.undeliveredActionsReady === next.undeliveredActionsReady &&
        previous.undeliveredCanResume === next.undeliveredCanResume &&
        previous.undeliveredError === next.undeliveredError &&
        previous.undeliveredMessageIds === next.undeliveredMessageIds &&
        previous.onSelectSession === next.onSelectSession &&
        previous.onRewind === next.onRewind &&
        previous.onUndeliveredResend === next.onUndeliveredResend &&
        previous.onUndeliveredDiscard === next.onUndeliveredDiscard &&
        previous.sessions === next.sessions
      )
    case 'peer':
    case 'subagent_report':
    case 'assistant':
    case 'narration':
    case 'thinking':
      return (
        previous.onSelectSession === next.onSelectSession &&
        previous.onCommandExecuted === next.onCommandExecuted &&
        previous.onCommandStarted === next.onCommandStarted &&
        previous.sessionId === next.sessionId &&
        previous.onRewind === next.onRewind &&
        previous.sessions === next.sessions
      )
    case 'question':
      return (
        previous.actions === next.actions &&
        previous.actionsReady === next.actionsReady &&
        previous.onAction === next.onAction &&
        previous.onOpenInTerminal === next.onOpenInTerminal &&
        previous.openInTerminalStatus === next.openInTerminalStatus &&
        previous.sessionEngine === next.sessionEngine
      )
    case 'proposal':
      return previous.onAction === next.onAction
    case 'todo':
      return previous.onAction === next.onAction
    case 'permission':
      return (
        previous.actions === next.actions &&
        previous.actionsReady === next.actionsReady &&
        previous.pendingAction === next.pendingAction &&
        previous.onAction === next.onAction &&
        previous.onOpenInTerminal === next.onOpenInTerminal &&
        previous.openInTerminalStatus === next.openInTerminalStatus &&
        previous.sessionEngine === next.sessionEngine
      )
    case 'permission_denied':
      return (
        previous.actions === next.actions &&
        previous.actionsReady === next.actionsReady &&
        previous.pendingAction === next.pendingAction &&
        previous.onAction === next.onAction
      )
    case 'event':
    case 'tool_summary':
    case 'tool_in_progress':
    case 'file_attachment':
      return true
  }
}

export const ConversationMessageRow = memo(function ConversationMessageRow(
  props: ConversationMessageRowProps,
) {
  return renderConversationMessage(props)
}, areConversationMessagePropsEqual)
