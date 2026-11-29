import { type RefObject, useCallback, useEffect, useRef, useState } from 'react'

import { isConversationResponse } from '#components/conversation-pane-response'
import { requestJson } from '#components/conversation-requests'
import type { ConversationResponse } from '#types'

type UseLinkedMessageWindowOptions = {
  sessionId: string
  linkedMessageId: string | null
  conversationRef: RefObject<ConversationResponse>
  conversationSessionId: RefObject<string | null>
  requestGeneration: RefObject<number>
  refreshRef: RefObject<(() => Promise<void>) | null>
  setError: (message: string | null) => void
  clearErrors: () => void
  onMessageMissing?: () => void
  pageLimit: number
}

export function useLinkedMessageWindow({
  sessionId,
  linkedMessageId,
  conversationRef,
  conversationSessionId,
  requestGeneration,
  refreshRef,
  setError,
  clearErrors,
  onMessageMissing,
  pageLimit,
}: UseLinkedMessageWindowOptions) {
  const [newerMessages, setNewerMessages] = useState<
    ConversationResponse['messages']
  >([])
  const newerMessagesRef = useRef(newerMessages)
  const [newerStart, setNewerStart] = useState(0)
  const newerStartRef = useRef(newerStart)
  const [latestMessages, setLatestMessages] = useState<
    ConversationResponse['messages']
  >([])
  const [latestStart, setLatestStart] = useState(0)
  const latestStartRef = useRef(latestStart)
  const [loadingNewer, setLoadingNewer] = useState(false)
  const loadingNewerRef = useRef(false)
  const linkedMessageIdRef = useRef<string | null>(null)
  linkedMessageIdRef.current = linkedMessageId
  const onMessageMissingRef = useRef(onMessageMissing)
  onMessageMissingRef.current = onMessageMissing
  const resolvedMissingMessageIdRef = useRef<string | null>(null)
  const linkedWindowRef = useRef(false)
  const linkedWindowMessageIdRef = useRef<string | null>(null)
  const forceLatestRequestRef = useRef(false)
  const newerRequestGeneration = useRef(0)

  const resetPages = useCallback((start: number) => {
    newerRequestGeneration.current += 1
    loadingNewerRef.current = false
    setLoadingNewer(false)
    newerMessagesRef.current = []
    setNewerMessages([])
    newerStartRef.current = start
    setNewerStart(start)
    latestStartRef.current = 0
    setLatestStart(0)
    setLatestMessages([])
  }, [])

  const loadNewer = useCallback(() => {
    if (!linkedWindowRef.current || loadingNewerRef.current) return
    const current = conversationRef.current
    const requestedEpoch = current.epoch
    const from = newerStartRef.current + newerMessagesRef.current.length
    if (from >= latestStartRef.current) return
    loadingNewerRef.current = true
    setLoadingNewer(true)
    const generation = newerRequestGeneration.current + 1
    newerRequestGeneration.current = generation
    const epochQuery =
      current.epoch === undefined
        ? ''
        : `&epoch=${encodeURIComponent(current.epoch)}`
    void requestJson(
      `/api/sessions/${encodeURIComponent(sessionId)}/messages?from=${String(from)}&limit=${String(pageLimit)}${epochQuery}`,
      isConversationResponse,
    ).match(
      (response) => {
        if (newerRequestGeneration.current !== generation) return
        if (conversationSessionId.current !== sessionId) return
        if (conversationRef.current.epoch !== requestedEpoch) {
          loadingNewerRef.current = false
          setLoadingNewer(false)
          void refreshRef.current?.()
          return
        }
        const expectedStart =
          newerStartRef.current + newerMessagesRef.current.length
        if (
          response.start !== expectedStart ||
          response.epoch !== requestedEpoch ||
          (response.messages.length === 0 &&
            expectedStart < latestStartRef.current)
        ) {
          loadingNewerRef.current = false
          setLoadingNewer(false)
          void refreshRef.current?.()
          return
        }
        const uniqueCount = Math.max(0, latestStartRef.current - expectedStart)
        const nextMessages = [
          ...newerMessagesRef.current,
          ...response.messages.slice(0, uniqueCount),
        ]
        newerMessagesRef.current = nextMessages
        setNewerMessages(nextMessages)
        clearErrors()
        loadingNewerRef.current = false
        setLoadingNewer(false)
      },
      (requestError) => {
        if (newerRequestGeneration.current !== generation) return
        setError(requestError.message)
        loadingNewerRef.current = false
        setLoadingNewer(false)
      },
    )
  }, [
    conversationRef,
    conversationSessionId,
    clearErrors,
    pageLimit,
    refreshRef,
    sessionId,
    setError,
  ])

  const returnToLatest = useCallback(() => {
    requestGeneration.current += 1
    linkedWindowRef.current = false
    linkedWindowMessageIdRef.current = null
    forceLatestRequestRef.current = true
    resetPages(0)
    void refreshRef.current?.()
  }, [refreshRef, requestGeneration, resetPages])

  useEffect(() => {
    linkedWindowRef.current = false
    linkedWindowMessageIdRef.current = null
    resetPages(0)
    return () => {
      newerRequestGeneration.current += 1
      loadingNewerRef.current = false
    }
  }, [resetPages, sessionId])

  return {
    forceLatestRequestRef,
    latestMessages,
    latestStart,
    latestStartRef,
    linkedMessageIdRef,
    linkedWindowMessageIdRef,
    linkedWindowRef,
    loadNewer,
    loadingNewer,
    newerMessages,
    newerStart,
    onMessageMissingRef,
    resolvedMissingMessageIdRef,
    returnToLatest,
    resetPages,
    setLatestMessages,
    setLatestStart,
  }
}
