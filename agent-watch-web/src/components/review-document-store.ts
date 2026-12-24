import {
  createContext,
  createElement,
  type Dispatch,
  type PropsWithChildren,
  type SetStateAction,
  useContext,
  useState,
} from 'react'

import type { ReviewDocumentStates } from '#components/review-document-operation'

type ReviewDocumentReads = {
  requestIds: Map<string, number>
  inFlightReads: Map<string, Set<number>>
}

const noStates: ReviewDocumentStates = {}

function useReviewDocumentStoreValue() {
  const [sessions, setSessions] = useState<
    Record<string, ReviewDocumentStates>
  >({})
  const [refreshCounts, setRefreshCounts] = useState<Record<string, number>>({})
  const [reads] = useState(() => new Map<string, ReviewDocumentReads>())
  return {
    sessions,
    setSessions,
    refreshCounts,
    setRefreshCounts,
    reads,
  }
}

const ReviewDocumentStoreContext = createContext<ReturnType<
  typeof useReviewDocumentStoreValue
> | null>(null)

export function ReviewDocumentStoreProvider({ children }: PropsWithChildren) {
  const store = useReviewDocumentStoreValue()
  return createElement(
    ReviewDocumentStoreContext.Provider,
    { value: store },
    children,
  )
}

// Without a provider, the documents live only as long as the caller.
export function useSessionReviewDocuments(sessionId: string) {
  const localStore = useReviewDocumentStoreValue()
  const store = useContext(ReviewDocumentStoreContext) ?? localStore
  // An operation or a read can outlive the pane that started it, so the order
  // of reads is tracked here rather than in the pane.
  let reads = store.reads.get(sessionId)
  if (reads === undefined) {
    reads = { requestIds: new Map(), inFlightReads: new Map() }
    store.reads.set(sessionId, reads)
  }
  const setStates: Dispatch<SetStateAction<ReviewDocumentStates>> = (
    update,
  ) => {
    store.setSessions((sessions) => {
      const current = sessions[sessionId] ?? noStates
      const next = typeof update === 'function' ? update(current) : update
      return next === current ? sessions : { ...sessions, [sessionId]: next }
    })
  }
  return {
    ...reads,
    states: store.sessions[sessionId] ?? noStates,
    setStates,
    refreshCounts: store.refreshCounts,
    setRefreshCounts: store.setRefreshCounts,
  }
}
