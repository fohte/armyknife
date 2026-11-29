import {
  useConversationMessageElements,
  type UseConversationMessageElementsOptions,
} from '#components/use-conversation-message-elements'
import { useUndeliveredPromptActions } from '#components/use-undelivered-prompt-actions'

type UseConversationPaneMessageElementsOptions = Omit<
  UseConversationMessageElementsOptions,
  'sessionId' | 'undeliveredPromptActions'
> & {
  sessionId: string
  sessionTitle: string
  onResume: () => Promise<boolean>
  onRefresh: () => Promise<void>
}

type MessagePage = Pick<
  UseConversationPaneMessageElementsOptions,
  'messages' | 'start' | 'messageImageSources'
>

type UseConversationPaneMessagePagesOptions = Omit<
  UseConversationPaneMessageElementsOptions,
  'messages' | 'start' | 'messageImageSources'
> & {
  conversation: MessagePage
  newer: MessagePage
  linkedWindow: MessagePage
}

export function useConversationPaneMessagePages({
  conversation,
  newer,
  linkedWindow,
  sessionId,
  sessionTitle,
  onResume,
  onRefresh,
  ...options
}: UseConversationPaneMessagePagesOptions) {
  const undeliveredPromptActions = useUndeliveredPromptActions({
    sessionId,
    sessionTitle,
    onResume,
    onRefresh,
  })
  const messageElementOptions = {
    ...options,
    sessionId,
    undeliveredPromptActions,
  }
  const conversationElements = useConversationMessageElements({
    ...messageElementOptions,
    ...conversation,
  })
  const newerElements = useConversationMessageElements({
    ...messageElementOptions,
    ...newer,
  })
  const linkedWindowElements = useConversationMessageElements({
    ...messageElementOptions,
    ...linkedWindow,
  })
  return {
    conversation: conversationElements,
    newer: newerElements,
    linkedWindow: linkedWindowElements,
  }
}
