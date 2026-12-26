import { memo } from 'react'

import {
  type ConversationMessageRowProps,
  renderConversationMessage,
} from '#components/conversation-message'
import { FileReferenceScope } from '#components/file-reference-scope'
import { MarkdownCommandContextProvider } from '#components/markdown-command-context'
import { ReferenceWriter } from '#components/markdown-reference-links'

function areConversationMessagePropsEqual(
  previous: ConversationMessageRowProps,
  next: ConversationMessageRowProps,
): boolean {
  if (
    previous.message !== next.message ||
    previous.imageSources !== next.imageSources ||
    previous.isMobile !== next.isMobile ||
    previous.isTurnRunning !== next.isTurnRunning ||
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
        previous.sessionId === next.sessionId &&
        previous.actions?.rewind === next.actions?.rewind &&
        previous.undelivered === next.undelivered &&
        previous.held === next.held &&
        previous.onSelectSession === next.onSelectSession &&
        previous.onRewind === next.onRewind &&
        previous.messageActionsOpen === next.messageActionsOpen &&
        previous.messageActionsIndex === next.messageActionsIndex &&
        previous.onMobileMessageTap === next.onMobileMessageTap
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
        previous.messageActionsOpen === next.messageActionsOpen &&
        previous.messageActionsIndex === next.messageActionsIndex &&
        previous.onMobileMessageTap === next.onMobileMessageTap
      )
    case 'question':
      return (
        previous.titleAbove === next.titleAbove &&
        previous.actions === next.actions &&
        previous.actionsReady === next.actionsReady &&
        previous.onAction === next.onAction &&
        previous.onOpenInTerminal === next.onOpenInTerminal &&
        previous.openInTerminalStatus === next.openInTerminalStatus &&
        previous.sessionEngine === next.sessionEngine &&
        previous.questionKeyboardActive === next.questionKeyboardActive
      )
    case 'proposal':
      return (
        previous.onAction === next.onAction &&
        previous.cardPresentation === next.cardPresentation
      )
    case 'todo':
      return (
        previous.onAction === next.onAction &&
        previous.cardPresentation === next.cardPresentation
      )
    case 'permission':
      return (
        previous.titleAbove === next.titleAbove &&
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
  const sourceSession =
    props.message.type === 'proposal' || props.message.type === 'todo'
      ? props.message.sourceSession
      : undefined
  // The session that wrote the message, whose repository its file paths are in,
  // and whose proposals and to-dos it names without a session ID.
  const writerId =
    sourceSession?.id ??
    (props.message.type === 'peer' && props.message.direction === 'from'
      ? props.message.session_id
      : props.sessionId)
  const message = renderConversationMessage(props)
  const content = (
    <ReferenceWriter.Provider value={writerId ?? null}>
      {writerId === undefined ? (
        message
      ) : (
        <FileReferenceScope sessionId={writerId}>{message}</FileReferenceScope>
      )}
    </ReferenceWriter.Provider>
  )
  if (sourceSession === undefined) return content

  return (
    <MarkdownCommandContextProvider
      sessionId={sourceSession.id}
      sessionTitle={sourceSession.title}
    >
      {content}
    </MarkdownCommandContextProvider>
  )
}, areConversationMessagePropsEqual)
