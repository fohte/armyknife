import {
  createContext,
  createElement,
  type PropsWithChildren,
  useContext,
  useState,
} from 'react'

import type { OwnMessageList } from '#components/own-message-list'
import type { ConversationResponse } from '#types'

const MAX_CACHED_CONVERSATIONS = 8

type CachedConversation = {
  conversation: ConversationResponse
  messagesLoadedAt: number
  ownMessages?: OwnMessageList | null
}

type SessionConversationCacheValue = {
  getCachedConversation: (sessionId: string) => CachedConversation | undefined
  setCachedConversation: (sessionId: string, cached: CachedConversation) => void
  setCachedOwnMessages: (
    sessionId: string,
    ownMessages: OwnMessageList | null,
  ) => void
  clearCachedConversation: (sessionId: string) => void
}

const SessionConversationCacheContext =
  createContext<SessionConversationCacheValue | null>(null)

function createSessionConversationCache(): SessionConversationCacheValue {
  const conversations = new Map<string, CachedConversation>()

  return {
    getCachedConversation(sessionId) {
      const cached = conversations.get(sessionId)
      if (cached === undefined) return undefined
      conversations.delete(sessionId)
      conversations.set(sessionId, cached)
      return cached
    },
    setCachedConversation(sessionId, cached) {
      const previous = conversations.get(sessionId)
      conversations.delete(sessionId)
      conversations.set(sessionId, { ...previous, ...cached })
      if (conversations.size > MAX_CACHED_CONVERSATIONS) {
        const oldestSessionId = conversations.keys().next().value
        if (oldestSessionId !== undefined) conversations.delete(oldestSessionId)
      }
    },
    setCachedOwnMessages(sessionId, ownMessages) {
      const cached = conversations.get(sessionId)
      if (cached !== undefined) cached.ownMessages = ownMessages
    },
    clearCachedConversation(sessionId) {
      conversations.delete(sessionId)
    },
  }
}

export function SessionConversationCacheProvider({
  children,
}: PropsWithChildren) {
  const [cache] = useState(() => createSessionConversationCache())

  return createElement(
    SessionConversationCacheContext.Provider,
    { value: cache },
    children,
  )
}

export function useSessionConversationCache() {
  return useContext(SessionConversationCacheContext)
}
