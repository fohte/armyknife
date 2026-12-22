import { useCallback, useEffect, useState } from 'react'

import { isReviewDocumentSummaryList } from '#components/conversation-pane-response'
import { requestJson } from '#components/conversation-requests'
import type { ReviewDocumentSummariesState } from '#components/review-document-summary'
import type { Session } from '#types'

type LoadedSummaries = {
  sessionId: string
  documentIds: string
  summaries: ReviewDocumentSummariesState
}

export function useReviewDocumentSummaries(session: Session) {
  const [loaded, setLoaded] = useState<LoadedSummaries | null>(null)
  const [summaryRequest, setSummaryRequest] = useState(0)
  // Compared by value: the feed sends a new array with every update.
  const documentIds = JSON.stringify(session.reviewDocumentIds ?? [])
  const retrySummaries = useCallback(() => {
    setSummaryRequest((request) => request + 1)
  }, [])

  useEffect(() => {
    setLoaded(null)
    if (documentIds === '[]') return

    let current = true
    const store = (summaries: ReviewDocumentSummariesState) => {
      if (current) {
        setLoaded({ sessionId: session.id, documentIds, summaries })
      }
    }
    void requestJson(
      `/api/sessions/${encodeURIComponent(session.id)}/review-documents`,
      isReviewDocumentSummaryList,
    ).match(
      (documents) => {
        store({ status: 'ready', summaries: documents })
      },
      (error) => {
        store({ status: 'unavailable', error: error.message })
      },
    )
    return () => {
      current = false
    }
  }, [documentIds, session.id, summaryRequest])

  return {
    summaries:
      loaded?.sessionId === session.id && loaded.documentIds === documentIds
        ? loaded.summaries
        : null,
    retrySummaries,
  }
}
