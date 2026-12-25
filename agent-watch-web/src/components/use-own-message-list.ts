import { useCallback, useEffect, useMemo, useRef, useState } from 'react'

import { requestJson } from '#components/conversation-requests'
import {
  advanceOwnMessageList,
  type LinkedWindowPages,
  loadedOwnMessageList,
  ownEntries,
  type OwnMessageEntry,
  ownMessageGap,
  type OwnMessageList,
  type OwnMessages,
} from '#components/own-message-list'
import { useSessionConversationCache } from '#components/session-conversation-cache'
import type { ConversationResponse } from '#types'

type UseOwnMessageListOptions = {
  sessionId: string
  // The latest side as the server has it.
  conversation: ConversationResponse
  // The latest side as it is shown, with the messages just sent.
  messages: ConversationResponse['messages']
  loaded: boolean
  linkedWindow: LinkedWindowPages | null
}

const NO_ENTRIES: readonly OwnMessageEntry[] = []

function isOwnMessagesResponse(value: unknown): value is {
  count: number
  messages: {
    id: string
    index: number
    timestamp?: string
    text: string
  }[]
} {
  if (typeof value !== 'object' || value === null) return false
  const messages: unknown = Reflect.get(value, 'messages')
  return (
    typeof Reflect.get(value, 'count') === 'number' &&
    Array.isArray(messages) &&
    messages.every(
      (message: unknown) =>
        typeof message === 'object' &&
        message !== null &&
        typeof Reflect.get(message, 'id') === 'string' &&
        typeof Reflect.get(message, 'index') === 'number' &&
        typeof Reflect.get(message, 'text') === 'string' &&
        ['string', 'undefined'].includes(
          typeof Reflect.get(message, 'timestamp'),
        ),
    )
  )
}

export function useOwnMessageList({
  sessionId,
  conversation,
  messages,
  loaded,
  linkedWindow,
}: UseOwnMessageListOptions) {
  const cache = useSessionConversationCache()
  const [cachedList] = useState(() => {
    const cached = cache?.getCachedConversation(sessionId)
    return cached?.ownMessages?.conversation.epoch ===
      cached?.conversation.epoch
      ? (cached?.ownMessages ?? null)
      : null
  })
  const listRef = useRef<OwnMessageList | null>(cachedList)
  const conversationRef = useRef(conversation)
  conversationRef.current = conversation
  const loadedRef = useRef(loaded)
  loadedRef.current = loaded
  const requestRef = useRef<Promise<string | null> | null>(null)
  const failedRef = useRef<{ epoch: string | undefined } | null>(null)
  // Renders again when a list arrives, which is held in a ref.
  const [, setArrivals] = useState(0)

  const store = useCallback(
    (list: OwnMessageList | null) => {
      listRef.current = list
      cache?.setCachedOwnMessages(sessionId, list)
    },
    [cache, sessionId],
  )

  // The list of the conversation as it is now, or null when it has to be asked
  // for.
  const sync = useCallback(() => {
    if (!loadedRef.current) return null
    const current = conversationRef.current
    const previous = listRef.current
    if (previous?.conversation === current) return previous
    const list =
      (previous === null ? null : advanceOwnMessageList(previous, current)) ??
      loadedOwnMessageList(current)
    store(list)
    return list
  }, [store])

  // Resolves to the message of the error that kept the list from loading.
  const load = useCallback(
    function load(): Promise<string | null> {
      if (requestRef.current !== null) return requestRef.current
      if (!loadedRef.current) return Promise.resolve(null)
      const requested = conversationRef.current
      const epochQuery =
        requested.epoch === undefined
          ? ''
          : `&epoch=${encodeURIComponent(requested.epoch)}`
      const request = requestJson(
        `/api/sessions/${encodeURIComponent(sessionId)}/own-messages?before=${String(requested.start)}${epochQuery}`,
        isOwnMessagesResponse,
      )
        .match(
          (response) => {
            requestRef.current = null
            // The conversation asked about has been read again under another
            // epoch.
            if (conversationRef.current.epoch !== requested.epoch) {
              return sync() === null ? load() : null
            }
            store({
              head: response.count,
              prefix: response.messages.map(
                ({ id, index, timestamp, text }) => ({
                  id,
                  index,
                  timestamp,
                  text,
                }),
              ),
              conversation: requested,
            })
            setArrivals((count) => count + 1)
            return null
          },
          (requestError) => {
            requestRef.current = null
            failedRef.current = { epoch: requested.epoch }
            return requestError.message
          },
        )
        // Unwraps the type of a request made again above.
        .then((error) => error)
      requestRef.current = request
      return request
    },
    [sessionId, store, sync],
  )

  useEffect(() => {
    if (!loaded || sync() !== null) return
    // A failed request is made again by a move the user asks for, not by every
    // refresh.
    if (
      failedRef.current !== null &&
      failedRef.current.epoch === conversation.epoch
    ) {
      return
    }
    void load()
  }, [conversation, load, loaded, sync])

  const list = sync()
  const head = list?.head ?? 0
  const prefix = list?.prefix ?? NO_ENTRIES
  const complete = list !== null
  const latest = useMemo(
    () => ownEntries(messages, head, conversation.start),
    [messages, head, conversation.start],
  )
  const latestStart = linkedWindow?.latestStart
  const windowStart = linkedWindow?.window.start
  const windowMessages = linkedWindow?.window.messages
  const newerStart = linkedWindow?.newer.start
  const newerMessages = linkedWindow?.newer.messages
  const gap = useMemo(
    () =>
      !complete ||
      latestStart === undefined ||
      windowStart === undefined ||
      windowMessages === undefined ||
      newerStart === undefined ||
      newerMessages === undefined
        ? null
        : ownMessageGap({ prefix, latest }, head, {
            latestStart,
            window: { start: windowStart, messages: windowMessages },
            newer: { start: newerStart, messages: newerMessages },
          }),
    [
      complete,
      prefix,
      latest,
      head,
      latestStart,
      windowStart,
      windowMessages,
      newerStart,
      newerMessages,
    ],
  )

  // The list as it is now, which may be ahead of what has been rendered.
  const read = (): OwnMessages => {
    const list = sync()
    const head = list?.head ?? 0
    const latest = ownEntries(messages, head, conversation.start)
    if (list === null) return { entries: latest, complete: false, gap: null }
    return {
      entries: [...list.prefix, ...latest],
      complete: true,
      gap:
        linkedWindow === null
          ? null
          : ownMessageGap({ prefix: list.prefix, latest }, head, linkedWindow),
    }
  }

  return { head, prefix, latest, complete, gap, read, load }
}
