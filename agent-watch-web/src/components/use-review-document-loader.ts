import { useCallback, useEffect, useRef, useState } from 'react'

import { isReviewDocumentResponse } from '#components/conversation-pane-response'
import { requestJson } from '#components/conversation-requests'
import {
  hasUnsavedReviewDocumentChanges,
  type ReviewDocumentState,
  type ReviewDocumentStates,
} from '#components/review-document-operation'

type UseReviewDocumentLoaderOptions = {
  sessionId: string
  sessionUpdatedAt?: string | null | undefined
  sessionRefreshRevision: number
  selectedDocumentId: string | null
  active: boolean
}

export function useReviewDocumentLoader({
  sessionId,
  sessionUpdatedAt,
  sessionRefreshRevision,
  selectedDocumentId,
  active,
}: UseReviewDocumentLoaderOptions) {
  const [states, setStates] = useState<ReviewDocumentStates>({})
  const [retryCounts, setRetryCounts] = useState<Record<string, number>>({})
  const [refreshCounts, setRefreshCounts] = useState<Record<string, number>>({})
  const requestedDocuments = useRef(new Map<string, string>())
  const requestIds = useRef(new Map<string, number>())
  const inFlightReads = useRef(new Map<string, Set<number>>())
  const retryCount =
    selectedDocumentId === null ? 0 : (retryCounts[selectedDocumentId] ?? 0)
  const refreshCount =
    selectedDocumentId === null ? 0 : (refreshCounts[selectedDocumentId] ?? 0)
  const state =
    selectedDocumentId === null ? null : (states[selectedDocumentId] ?? null)
  const actionInProgress =
    state?.saveStatus === 'saving' ||
    state?.saveStatus === 'finishing' ||
    state?.saveStatus === 'submitting'

  const updateSelectedDocument = (
    update: (state: ReviewDocumentState) => ReviewDocumentState,
  ) => {
    if (selectedDocumentId === null) return
    setStates((current) => {
      const state = current[selectedDocumentId]
      return state === undefined
        ? current
        : { ...current, [selectedDocumentId]: update(state) }
    })
  }
  const invalidateReads = (documentId: string) => {
    if ((inFlightReads.current.get(documentId)?.size ?? 0) > 0) {
      setStates((current) => {
        const state = current[documentId]
        return state === undefined || state.sessionId !== sessionId
          ? current
          : {
              ...current,
              [documentId]: { ...state, refreshAfterAction: true },
            }
      })
    }
    requestIds.current.set(
      documentId,
      (requestIds.current.get(documentId) ?? 0) + 1,
    )
    inFlightReads.current.delete(documentId)
  }
  const refreshSelectedDocument = useCallback(() => {
    if (selectedDocumentId === null) return
    setRefreshCounts((counts) => ({
      ...counts,
      [selectedDocumentId]: (counts[selectedDocumentId] ?? 0) + 1,
    }))
  }, [selectedDocumentId])
  const finishRead = (documentId: string, requestId: number) => {
    const requests = inFlightReads.current.get(documentId)
    if (requests === undefined) return
    requests.delete(requestId)
    if (requests.size === 0) inFlightReads.current.delete(documentId)
  }

  useEffect(() => {
    if (selectedDocumentId === null) return
    const refreshDocument = refreshSelectedDocument
    window.addEventListener('focus', refreshDocument)
    window.addEventListener('review-documents-changed', refreshDocument)
    return () => {
      window.removeEventListener('focus', refreshDocument)
      window.removeEventListener('review-documents-changed', refreshDocument)
    }
  }, [refreshSelectedDocument, selectedDocumentId])

  useEffect(() => {
    if (selectedDocumentId === null || !active) return
    const requestKey = `${sessionId}:${selectedDocumentId}:${String(sessionRefreshRevision)}:${sessionUpdatedAt ?? ''}:${String(retryCount)}:${String(refreshCount)}`
    if (requestedDocuments.current.get(selectedDocumentId) === requestKey)
      return
    requestedDocuments.current.set(selectedDocumentId, requestKey)
    const requestId = (requestIds.current.get(selectedDocumentId) ?? 0) + 1
    requestIds.current.set(selectedDocumentId, requestId)
    const requests = inFlightReads.current.get(selectedDocumentId) ?? new Set()
    requests.add(requestId)
    inFlightReads.current.set(selectedDocumentId, requests)
    setStates((current) => {
      const state = current[selectedDocumentId]
      return {
        ...current,
        [selectedDocumentId]:
          state?.sessionId === sessionId
            ? {
                ...state,
                error: null,
                loading: true,
                refreshError: null,
                ...(actionInProgress ? { refreshAfterAction: true } : {}),
              }
            : {
                sessionId,
                reviewDocumentId: selectedDocumentId,
                document: null,
                loadedDocument: null,
                error: null,
                loading: true,
                refreshError: null,
                refreshAfterAction: false,
                saveStatus: 'idle',
                saveError: null,
                newerVersionAvailable: false,
                latestDocument: null,
                latestUpdatedAt: null,
                prConflictPending: false,
                syncedAt: null,
                conflictView: 'none',
                previousEdits: [],
                view: 'preview',
              },
      }
    })
    void requestJson(
      `/api/sessions/${encodeURIComponent(sessionId)}/review-documents/${encodeURIComponent(selectedDocumentId)}`,
      isReviewDocumentResponse,
    ).match(
      (document) => {
        finishRead(selectedDocumentId, requestId)
        setStates((current) => {
          if (requestIds.current.get(selectedDocumentId) !== requestId) {
            return current
          }
          const currentState = current[document.id]
          let nextState: ReviewDocumentState
          if (
            currentState?.sessionId === sessionId &&
            currentState.document !== null
          ) {
            const actionIsActive =
              currentState.saveStatus === 'saving' ||
              currentState.saveStatus === 'finishing' ||
              currentState.saveStatus === 'submitting'
            if (actionIsActive) {
              nextState = {
                ...currentState,
                error: null,
                loading: false,
                refreshError: null,
                refreshAfterAction: true,
              }
            } else if (
              hasUnsavedReviewDocumentChanges(currentState) ||
              currentState.prConflictPending === true
            ) {
              const latestDocument =
                currentState.loadedDocument?.revision === document.revision
                  ? (currentState.latestDocument ?? null)
                  : document
              nextState = {
                ...currentState,
                error: null,
                loading: false,
                refreshError: null,
                refreshAfterAction: false,
                newerVersionAvailable:
                  currentState.loadedDocument?.revision !==
                  latestDocument?.revision,
                latestDocument,
                latestUpdatedAt:
                  currentState.loadedDocument?.revision !== document.revision
                    ? (currentState.latestUpdatedAt ?? new Date().toISOString())
                    : (currentState.latestUpdatedAt ?? null),
              }
            } else {
              const documentWasUpdated =
                currentState.loadedDocument?.revision !== document.revision
              nextState = {
                ...currentState,
                reviewDocumentId: document.id,
                document,
                loadedDocument: document,
                error: null,
                loading: false,
                refreshError: null,
                refreshAfterAction: false,
                saveStatus:
                  currentState.saveStatus === 'error' ? 'error' : 'idle',
                saveError:
                  currentState.saveStatus === 'error'
                    ? currentState.saveError
                    : null,
                pendingAction: undefined,
                newerVersionAvailable: false,
                latestDocument: null,
                latestUpdatedAt: null,
                prConflictPending: false,
                syncedAt: documentWasUpdated
                  ? new Date().toISOString()
                  : (currentState.syncedAt ?? null),
                conflictView:
                  currentState.conflictView === 'reedit' ? 'reedit' : 'none',
              }
            }
          } else {
            nextState = {
              sessionId,
              reviewDocumentId: document.id,
              document,
              loadedDocument: document,
              error: null,
              loading: false,
              refreshError: null,
              refreshAfterAction: false,
              saveStatus: 'idle',
              saveError: null,
              newerVersionAvailable: false,
              latestDocument: null,
              latestUpdatedAt: null,
              prConflictPending: false,
              syncedAt: null,
              conflictView: 'none',
              previousEdits: [],
              view: 'preview',
            }
          }
          return { ...current, [document.id]: nextState }
        })
      },
      (error) => {
        finishRead(selectedDocumentId, requestId)
        setStates((current) => {
          if (requestIds.current.get(selectedDocumentId) !== requestId) {
            return current
          }
          const currentState = current[selectedDocumentId]
          return {
            ...current,
            [selectedDocumentId]:
              currentState?.sessionId === sessionId &&
              currentState.document !== null
                ? {
                    ...currentState,
                    loading: false,
                    refreshError: error.message,
                  }
                : {
                    sessionId,
                    reviewDocumentId: selectedDocumentId,
                    document: null,
                    loadedDocument: null,
                    error: error.message,
                    loading: false,
                    refreshError: null,
                    refreshAfterAction: false,
                    saveStatus: 'idle',
                    saveError: null,
                    newerVersionAvailable: false,
                    latestDocument: null,
                    latestUpdatedAt: null,
                    prConflictPending: false,
                    syncedAt: null,
                    conflictView: 'none',
                    previousEdits: [],
                    view: 'preview',
                  },
          }
        })
      },
    )
  }, [
    active,
    sessionId,
    sessionRefreshRevision,
    sessionUpdatedAt,
    selectedDocumentId,
    retryCount,
    refreshCount,
  ])

  useEffect(() => {
    if (
      selectedDocumentId === null ||
      state?.refreshAfterAction !== true ||
      actionInProgress
    ) {
      return
    }
    setStates((current) => {
      const currentState = current[selectedDocumentId]
      return currentState?.refreshAfterAction !== true
        ? current
        : {
            ...current,
            [selectedDocumentId]: {
              ...currentState,
              refreshAfterAction: false,
            },
          }
    })
    setRefreshCounts((counts) => ({
      ...counts,
      [selectedDocumentId]: (counts[selectedDocumentId] ?? 0) + 1,
    }))
  }, [actionInProgress, selectedDocumentId, state?.refreshAfterAction])

  const retry = () => {
    if (selectedDocumentId === null) return
    setStates((current) => {
      const currentState = current[selectedDocumentId]
      return currentState === undefined
        ? current
        : {
            ...current,
            [selectedDocumentId]: {
              ...currentState,
              error: null,
              loading: true,
              refreshError: null,
            },
          }
    })
    setRetryCounts((counts) => ({
      ...counts,
      [selectedDocumentId]: (counts[selectedDocumentId] ?? 0) + 1,
    }))
  }

  return {
    state,
    setStates,
    updateSelectedDocument,
    invalidateReads,
    refresh: refreshSelectedDocument,
    retry,
  }
}
