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

export function useConversationPaneMessageElements({
  sessionId,
  sessionTitle,
  onResume,
  onRefresh,
  ...options
}: UseConversationPaneMessageElementsOptions) {
  const undeliveredPromptActions = useUndeliveredPromptActions({
    sessionId,
    sessionTitle,
    onResume,
    onRefresh,
  })
  return useConversationMessageElements({
    ...options,
    sessionId,
    undeliveredPromptActions,
  })
}
