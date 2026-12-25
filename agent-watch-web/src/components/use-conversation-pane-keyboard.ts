import { type KeyboardEvent as ReactKeyboardEvent, useCallback } from 'react'

import { handleComposeEnter, isImeKey } from '#components/compose-keys'

type UseConversationPaneKeyboardOptions = {
  isMobile: boolean
  canInterrupt: boolean
  interruptPending: boolean
  interrupt: () => void
  updateDraft: (draft: string) => void
  sendMessage: (options?: { whenIdle: boolean }) => Promise<unknown>
  // Whether ⌘↵ holds the message until the session is idle.
  canSendWhenIdle: boolean
}

export function useConversationPaneKeyboard({
  isMobile,
  canInterrupt,
  interruptPending,
  interrupt,
  updateDraft,
  sendMessage,
  canSendWhenIdle,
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
          submit: () =>
            void sendMessage(
              canSendWhenIdle && event.metaKey && !event.ctrlKey
                ? { whenIdle: true }
                : undefined,
            ),
        })
      }
    },
    [
      canInterrupt,
      canSendWhenIdle,
      interrupt,
      interruptPending,
      isMobile,
      sendMessage,
      updateDraft,
    ],
  )
}
