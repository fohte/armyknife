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
  trailing: MessagePage
  newer: MessagePage
  linkedWindow: MessagePage
}

export function useConversationPaneMessagePages({
  conversation,
  trailing,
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
  const trailingElements = useConversationMessageElements({
    ...messageElementOptions,
    ...trailing,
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
    trailing: trailingElements,
    newer: newerElements,
    linkedWindow: linkedWindowElements,
  }
}
