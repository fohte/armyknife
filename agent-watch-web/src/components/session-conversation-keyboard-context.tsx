import { createContext, useContext } from 'react'

const SessionConversationKeyboardActiveContext = createContext(true)

export const SessionConversationKeyboardActiveProvider =
  SessionConversationKeyboardActiveContext.Provider

export function useSessionConversationKeyboardActive() {
  return useContext(SessionConversationKeyboardActiveContext)
}
