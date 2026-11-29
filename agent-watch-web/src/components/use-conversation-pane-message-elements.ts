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
  'messages' | 'start'
>

type UseConversationPaneMessagePagesOptions = Omit<
  UseConversationPaneMessageElementsOptions,
  'messages' | 'start'
> & {
  conversation: MessagePage
  newer: MessagePage
  latest: MessagePage
}

export function useConversationPaneMessagePages({
  conversation,
  newer,
  latest,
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
  const latestElements = useConversationMessageElements({
    ...messageElementOptions,
    ...latest,
  })
  return {
    conversation: conversationElements,
    newer: newerElements,
    latest: latestElements,
  }
}
