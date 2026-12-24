import { type KeyboardEvent as ReactKeyboardEvent, useCallback } from 'react'

import { handleComposeEnter, isImeKey } from '#components/compose-keys'

type UseConversationPaneKeyboardOptions = {
  isMobile: boolean
  canInterrupt: boolean
  interruptPending: boolean
  interrupt: () => void
  updateDraft: (draft: string) => void
  sendMessage: () => Promise<unknown>
}

export function useConversationPaneKeyboard({
  isMobile,
  canInterrupt,
  interruptPending,
  interrupt,
  updateDraft,
  sendMessage,
}: UseConversationPaneKeyboardOptions) {
  return useCallback(
    (event: ReactKeyboardEvent<HTMLTextAreaElement>) => {
      if (isImeKey(event)) return
      if (event.key === 'Escape' && canInterrupt && !interruptPending) {
        event.preventDefault()
        interrupt()
        return
      }
      if (event.key === 'Enter') {
        handleComposeEnter(event, {
          isMobile,
          updateDraft,
          submit: () => void sendMessage(),
        })
      }
    },
    [
      canInterrupt,
      interrupt,
      interruptPending,
      isMobile,
      sendMessage,
      updateDraft,
    ],
  )
}
