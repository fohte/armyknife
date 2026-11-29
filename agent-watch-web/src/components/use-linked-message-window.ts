import { errAsync, type Result } from 'neverthrow'
import { type RefObject, useCallback, useEffect, useRef, useState } from 'react'

import { isConversationResponse } from '#components/conversation-pane-response'
import { requestJson } from '#components/conversation-requests'
import type { ConversationResponse } from '#types'

type UseLinkedMessageWindowOptions = {
  sessionId: string
  linkedMessageId: string | null
  conversationSessionId: RefObject<string | null>
  latestConversationRef: RefObject<ConversationResponse | null>
  requestGeneration: RefObject<number>
  refreshRef: RefObject<(() => Promise<void>) | null>
  setLoading: (loading: boolean) => void
  setError: (message: string | null) => void
  clearErrors: () => void
  onMessageMissing?: () => void
  pageLimit: number
}

type RefreshLinkedMessageWindowOptions = {
  sessionPath: string
  requestedLinkedMessageId: string | null
  loadedConversation: ConversationResponse | null
  pendingPromptIdsQuery: string
  isCurrent: () => boolean
}

type LinkedMessageWindowRefresh =
  | { kind: 'normal' }
  | { kind: 'poll'; error: string | null }
  | {
      kind: 'lookup'
      messageResult: Result<ConversationResponse, Error>
      aroundFailure: { didFail: boolean; messageNotFound: boolean }
      aroundMessageId: string | null
      tailError: string | null
    }

export function useLinkedMessageWindow({
  sessionId,
  linkedMessageId,
  conversationSessionId,
  latestConversationRef,
  requestGeneration,
  refreshRef,
  setLoading,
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
  const latestMessagesRef = useRef(latestMessages)
  const [latestStart, setLatestStart] = useState(0)
  const latestStartRef = useRef(latestStart)
  const newerCursorStartRef = useRef(newerStart)
  const latestCursorStartRef = useRef(latestStart)
  // Prepending older pages shifts rendered indices, not the around cursor.
  const linkedWindowDisplayOffsetRef = useRef(0)
  const [loadingNewer, setLoadingNewer] = useState(false)
  const loadingNewerRef = useRef(false)
  const linkedMessageIdRef = useRef<string | null>(null)
  linkedMessageIdRef.current = linkedMessageId
  const onMessageMissingRef = useRef(onMessageMissing)
  onMessageMissingRef.current = onMessageMissing
  const resolvedMissingMessageIdRef = useRef<string | null>(null)
  const linkedWindowRef = useRef(false)
  const linkedWindowMessageIdRef = useRef<string | null>(null)
  // Older-cursor pages can have an epoch that differs from the around window.
  const linkedWindowEpochRef = useRef<string | undefined>(undefined)
  const forceLatestRequestRef = useRef(false)
  const newerRequestGeneration = useRef(0)

  const resetPages = useCallback(
    (start: number) => {
      newerRequestGeneration.current += 1
      loadingNewerRef.current = false
      setLoadingNewer(false)
      newerMessagesRef.current = []
      setNewerMessages([])
      newerStartRef.current = start
      setNewerStart(start)
      newerCursorStartRef.current = start
      latestCursorStartRef.current = 0
      linkedWindowDisplayOffsetRef.current = 0
      latestStartRef.current = 0
      setLatestStart(0)
      latestMessagesRef.current = []
      setLatestMessages([])
      latestConversationRef.current = null
    },
    [latestConversationRef],
  )

  const setLatestPage = useCallback(
    (
      cursorStart: number,
      messages: ConversationResponse['messages'],
      response: ConversationResponse | null,
    ) => {
      const start = cursorStart + linkedWindowDisplayOffsetRef.current
      latestCursorStartRef.current = cursorStart
      latestStartRef.current = start
      setLatestStart(start)
      latestMessagesRef.current = messages
      setLatestMessages(messages)
      latestConversationRef.current =
        response === null
          ? null
          : {
              ...response,
              start,
              total: response.total + linkedWindowDisplayOffsetRef.current,
            }
    },
    [latestConversationRef],
  )

  const shiftDisplayOffset = useCallback(
    (count: number) => {
      if (count <= 0) return
      linkedWindowDisplayOffsetRef.current += count
      newerStartRef.current += count
      setNewerStart(newerStartRef.current)
      latestStartRef.current += count
      setLatestStart(latestStartRef.current)
      if (latestConversationRef.current !== null) {
        latestConversationRef.current = {
          ...latestConversationRef.current,
          start: latestConversationRef.current.start + count,
          total: latestConversationRef.current.total + count,
        }
      }
    },
    [latestConversationRef],
  )

  const exitLinkedWindow = useCallback(() => {
    linkedWindowRef.current = false
    linkedWindowMessageIdRef.current = null
    linkedWindowEpochRef.current = undefined
    resetPages(0)
  }, [resetPages])

  const pollLinkedWindow = useCallback(
    async ({
      sessionPath,
      pendingPromptIdsQuery,
      isCurrent,
    }: RefreshLinkedMessageWindowOptions): Promise<LinkedMessageWindowRefresh> => {
      let cursor =
        latestCursorStartRef.current + latestMessagesRef.current.length
      const confirmedQueuedPromptIds = new Set(
        latestConversationRef.current?.confirmedQueuedPromptIds ?? [],
      )
      for (;;) {
        const epochQuery =
          linkedWindowEpochRef.current === undefined
            ? ''
            : `&epoch=${encodeURIComponent(linkedWindowEpochRef.current)}`
        const result = await requestJson(
          `${sessionPath}/messages?from=${String(cursor)}&limit=${String(pageLimit)}${epochQuery}${pendingPromptIdsQuery}`,
          isConversationResponse,
        )
        if (!isCurrent()) return { kind: 'poll', error: null }
        if (result.isErr()) return { kind: 'poll', error: result.error.message }
        const response = result.value
        if (
          response.epochReset === true ||
          response.start !== cursor ||
          response.epoch !== linkedWindowEpochRef.current
        ) {
          exitLinkedWindow()
          return { kind: 'normal' }
        }
        // Preserve loaded ranges so polling never moves seen messages back into the gap.
        const nextMessages = [
          ...latestMessagesRef.current,
          ...response.messages,
        ]
        latestMessagesRef.current = nextMessages
        setLatestMessages(nextMessages)
        for (const queuedPromptId of response.confirmedQueuedPromptIds ?? []) {
          confirmedQueuedPromptIds.add(queuedPromptId)
        }
        latestConversationRef.current = {
          ...response,
          start: latestStartRef.current,
          total: response.total + linkedWindowDisplayOffsetRef.current,
          messages: nextMessages,
          ...(confirmedQueuedPromptIds.size === 0
            ? {}
            : { confirmedQueuedPromptIds: [...confirmedQueuedPromptIds] }),
        }
        cursor += response.messages.length
        if (cursor >= response.total || response.messages.length === 0) break
      }
      return { kind: 'poll', error: null }
    },
    [exitLinkedWindow, latestConversationRef, pageLimit],
  )

  const loadNewer = useCallback(() => {
    if (!linkedWindowRef.current || loadingNewerRef.current) return
    const requestedEpoch = linkedWindowEpochRef.current
    const from = newerCursorStartRef.current + newerMessagesRef.current.length
    if (from >= latestCursorStartRef.current) return
    loadingNewerRef.current = true
    setLoadingNewer(true)
    const generation = newerRequestGeneration.current + 1
    newerRequestGeneration.current = generation
    const epochQuery =
      requestedEpoch === undefined
        ? ''
        : `&epoch=${encodeURIComponent(requestedEpoch)}`
    void requestJson(
      `/api/sessions/${encodeURIComponent(sessionId)}/messages?from=${String(from)}&limit=${String(pageLimit)}${epochQuery}`,
      isConversationResponse,
    ).match(
      (response) => {
        if (newerRequestGeneration.current !== generation) return
        if (conversationSessionId.current !== sessionId) return
        if (linkedWindowEpochRef.current !== requestedEpoch) {
          loadingNewerRef.current = false
          setLoadingNewer(false)
          void refreshRef.current?.()
          return
        }
        const expectedStart =
          newerCursorStartRef.current + newerMessagesRef.current.length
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
        const uniqueCount = Math.max(
          0,
          latestCursorStartRef.current - expectedStart,
        )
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
    conversationSessionId,
    clearErrors,
    pageLimit,
    refreshRef,
    sessionId,
    setError,
  ])

  const lookupLinkedMessage = useCallback(
    async ({
      sessionPath,
      requestedLinkedMessageId,
      loadedConversation,
      pendingPromptIdsQuery,
      isCurrent,
    }: RefreshLinkedMessageWindowOptions): Promise<LinkedMessageWindowRefresh> => {
      if (requestedLinkedMessageId === null) return { kind: 'normal' }
      const shouldLookupLinkedMessage =
        loadedConversation === null ||
        !loadedConversation.messages.some(
          (message) =>
            'id' in message && message.id === requestedLinkedMessageId,
        )
      if (!shouldLookupLinkedMessage) return { kind: 'normal' }

      const aroundMessageId = requestedLinkedMessageId
      const aroundFailure = { didFail: false, messageNotFound: false }
      setLoading(true)
      const aroundRequest = requestJson(
        `${sessionPath}/messages?around=${encodeURIComponent(aroundMessageId)}${pendingPromptIdsQuery}`,
        isConversationResponse,
      )
      const messageResult = await aroundRequest.orElse((requestError) => {
        aroundFailure.didFail = true
        if (requestError.message !== 'message_not_found') {
          return errAsync<ConversationResponse, Error>(requestError)
        }
        aroundFailure.messageNotFound = true
        return requestJson(
          `${sessionPath}/messages?limit=${String(pageLimit)}${pendingPromptIdsQuery}`,
          isConversationResponse,
        )
      })
      if (!isCurrent()) {
        return {
          kind: 'lookup',
          messageResult,
          aroundFailure,
          aroundMessageId,
          tailError: null,
        }
      }

      let tailError: string | null = null
      if (messageResult.isOk() && !aroundFailure.didFail) {
        linkedWindowRef.current = true
        linkedWindowMessageIdRef.current = aroundMessageId
        linkedWindowEpochRef.current = messageResult.value.epoch
        const anchorEnd =
          messageResult.value.start + messageResult.value.messages.length
        resetPages(anchorEnd)
        const tailStart = Math.max(
          anchorEnd,
          messageResult.value.total - pageLimit,
        )
        if (tailStart < messageResult.value.total) {
          const epochQuery =
            messageResult.value.epoch === undefined
              ? ''
              : `&epoch=${encodeURIComponent(messageResult.value.epoch)}`
          const tailResult = await requestJson(
            `${sessionPath}/messages?from=${String(tailStart)}&limit=${String(pageLimit)}${epochQuery}${pendingPromptIdsQuery}`,
            isConversationResponse,
          )
          if (!isCurrent()) {
            return {
              kind: 'lookup',
              messageResult,
              aroundFailure,
              aroundMessageId,
              tailError: null,
            }
          }
          if (tailResult.isOk()) {
            setLatestPage(
              tailResult.value.start,
              tailResult.value.messages,
              tailResult.value,
            )
          } else {
            tailError = tailResult.error.message
            setLatestPage(tailStart, [], null)
          }
        } else {
          setLatestPage(tailStart, [], null)
        }
      } else {
        exitLinkedWindow()
        if (
          aroundFailure.messageNotFound &&
          resolvedMissingMessageIdRef.current !== aroundMessageId
        ) {
          resolvedMissingMessageIdRef.current = aroundMessageId
          onMessageMissingRef.current?.()
        }
      }
      return {
        kind: 'lookup',
        messageResult,
        aroundFailure,
        aroundMessageId,
        tailError,
      }
    },
    [
      exitLinkedWindow,
      onMessageMissingRef,
      pageLimit,
      resetPages,
      resolvedMissingMessageIdRef,
      setLoading,
      setLatestPage,
    ],
  )

  const refreshLinkedMessageWindow = useCallback(
    (options: RefreshLinkedMessageWindowOptions) => {
      if (
        linkedWindowRef.current &&
        options.requestedLinkedMessageId !== null &&
        options.requestedLinkedMessageId !== linkedWindowMessageIdRef.current
      ) {
        exitLinkedWindow()
      }

      if (linkedWindowRef.current) return pollLinkedWindow(options)
      return lookupLinkedMessage(options)
    },
    [exitLinkedWindow, lookupLinkedMessage, pollLinkedWindow],
  )

  const returnToLatest = useCallback(() => {
    requestGeneration.current += 1
    exitLinkedWindow()
    forceLatestRequestRef.current = true
    void refreshRef.current?.()
  }, [exitLinkedWindow, refreshRef, requestGeneration])

  useEffect(() => {
    exitLinkedWindow()
    return () => {
      newerRequestGeneration.current += 1
      loadingNewerRef.current = false
    }
  }, [exitLinkedWindow, sessionId])

  return {
    forceLatestRequestRef,
    latestMessages,
    latestStart,
    linkedMessageIdRef,
    linkedWindowRef,
    loadNewer,
    loadingNewer,
    newerMessages,
    newerStart,
    returnToLatest,
    latestConversationRef,
    shiftDisplayOffset,
    refreshLinkedMessageWindow,
  }
}
