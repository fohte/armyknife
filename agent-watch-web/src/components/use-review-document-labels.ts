import { useEffect, useRef, useState } from 'react'

import {
  isNewIssueDraft,
  type ReviewDocumentSummary,
} from '#components/review-document-summary'
import { getRepositoryLabels } from '#repository-labels-api'

export function useReviewDocumentLabels(
  summary: ReviewDocumentSummary | undefined,
) {
  const repository =
    summary?.kind === 'issue_body' || isNewIssueDraft(summary)
      ? summary?.target.repository
      : undefined
  const requests = useRef(
    new Map<string, Promise<readonly string[] | undefined>>(),
  )
  const [labelsByRepository, setLabelsByRepository] = useState<
    Readonly<Record<string, readonly string[]>>
  >({})

  useEffect(() => {
    if (repository === undefined) return
    let active = true
    let request = requests.current.get(repository)
    if (request === undefined) {
      request = getRepositoryLabels(repository).match(
        (labels) => labels,
        () => undefined,
      )
      requests.current.set(repository, request)
    }
    void request.then((labels) => {
      if (!active || labels === undefined) return
      setLabelsByRepository((current) => ({ ...current, [repository]: labels }))
    })
    return () => {
      active = false
    }
  }, [repository])

  return repository === undefined ? [] : (labelsByRepository[repository] ?? [])
}
