import { useEffect } from 'react'

import { useOptionalAsyncActionFeedback } from '#async-action-feedback'
import type { SessionTabReference } from '#components/session-view-tabs'
import type { Session } from '#types'

type OpenDraftNavigationOptions = {
  sessions: readonly Session[]
  setSessionTabRequest: (request: SessionTabReference) => void
  openSessionInInbox: (id: string) => void
}

export function useOpenDraftNavigation({
  sessions,
  setSessionTabRequest,
  openSessionInInbox,
}: OpenDraftNavigationOptions) {
  const feedback = useOptionalAsyncActionFeedback()
  const action = feedback?.actions.find(
    ({ id }) => id === feedback.pendingOpenDraftActionId,
  )

  useEffect(() => {
    if (action === undefined) return
    feedback?.consumeOpenDraft()
    const session = sessions.find(({ id }) => id === action.sessionId)
    if (session === undefined) return
    const documentId = action.reviewDocumentId
    // Asking for a closed draft would show another one, or, with none left,
    // stay pending until the next draft opens.
    setSessionTabRequest(
      documentId !== undefined &&
        session.reviewDocumentIds?.includes(documentId) === true
        ? { sessionId: session.id, tabId: 'review-document', documentId }
        : { sessionId: session.id, tabId: 'conversation' },
    )
    openSessionInInbox(session.id)
  }, [action, feedback, openSessionInInbox, sessions, setSessionTabRequest])
}
