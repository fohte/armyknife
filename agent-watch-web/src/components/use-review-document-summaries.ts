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
    setLoaded(null)
    setSummaryRequest((request) => request + 1)
  }, [])

  useEffect(() => {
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

  const openSummaries = (): ReviewDocumentSummariesState | null => {
    if (loaded?.sessionId !== session.id) return null
    if (loaded.documentIds === documentIds) return loaded.summaries
    if (loaded.summaries.status !== 'ready') return null
    // Returning null during a reload would remount the panel and lose its input.
    const openIds = session.reviewDocumentIds ?? []
    const stillOpen = loaded.summaries.summaries.filter((summary) =>
      openIds.includes(summary.id),
    )
    return stillOpen.length === 0
      ? null
      : { status: 'ready', summaries: stillOpen }
  }

  return { summaries: openSummaries(), retrySummaries }
}
