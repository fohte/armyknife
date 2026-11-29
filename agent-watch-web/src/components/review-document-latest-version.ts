import type { ReviewDocumentResponse } from '#components/conversation-pane-response'
import type { ReviewDocumentState } from '#components/review-document-operation'

export function latestReviewDocumentState(
  state: Pick<
    ReviewDocumentState,
    'loadedDocument' | 'latestDocument' | 'latestUpdatedAt'
  >,
  response: ReviewDocumentResponse,
  detectedAt = new Date().toISOString(),
) {
  const latestDocument =
    state.loadedDocument?.revision === response.revision
      ? (state.latestDocument ?? null)
      : response
  const latestRevisionChanged =
    latestDocument?.revision !== state.latestDocument?.revision
  const newerVersionAvailable =
    latestDocument !== null &&
    latestDocument.revision !== state.loadedDocument?.revision

  return {
    newerVersionAvailable,
    latestDocument,
    latestUpdatedAt: newerVersionAvailable
      ? latestRevisionChanged
        ? detectedAt
        : (state.latestUpdatedAt ?? detectedAt)
      : null,
    ...(latestRevisionChanged && newerVersionAvailable
      ? { reeditBannerDismissed: false }
      : {}),
  }
}
