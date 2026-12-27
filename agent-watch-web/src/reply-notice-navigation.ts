import { getPendingCritReviewUrl } from '#components/conversation-crit-url'
import type { SessionTabReference } from '#components/session-view-tabs'
import type { ReplyNotice } from '#reply-notices'
import type { Session } from '#types'

function hasCritTab(session: Session) {
  return (
    getPendingCritReviewUrl(session) !== null ||
    (session.webUis ?? []).some(
      (webUi) => webUi.name === 'crit' && webUi.url.trim() !== '',
    )
  )
}

export function replyNoticeTabRequest(
  notice: ReplyNotice,
  session: Session | undefined,
): SessionTabReference {
  if (session === undefined || notice.kind !== 'Review') {
    return { sessionId: notice.sessionId, tabId: 'conversation' }
  }

  if (
    notice.documentId !== undefined &&
    session.reviewDocumentIds?.includes(notice.documentId) === true
  ) {
    return {
      sessionId: notice.sessionId,
      tabId: 'review-document',
      documentId: notice.documentId,
    }
  }

  if (notice.documentId === undefined && hasCritTab(session)) {
    return { sessionId: notice.sessionId, tabId: 'crit' }
  }

  return { sessionId: notice.sessionId, tabId: 'conversation' }
}
