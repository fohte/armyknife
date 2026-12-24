import { InboxItemMergeView } from '#components/inbox-item-merge-view'
import { PullRequestMergeConfirmation } from '#components/pull-request-merge-confirmation'
import { useConversationPaneHeaderMerge } from '#components/use-conversation-pane-header-merge'
import type { PullRequest, Session } from '#types'

export function InboxItemMerge({
  session,
  pullRequest,
  isMobile,
  onMergeStart,
}: {
  session: Session
  pullRequest: PullRequest
  isMobile: boolean
  onMergeStart: () => void
}) {
  const merge = useConversationPaneHeaderMerge({
    session,
    pullRequests: [pullRequest],
    onOpenMergeConfirmation: () => undefined,
  })
  const action = merge.mergeActionFor(pullRequest)

  return (
    <>
      <InboxItemMergeView
        pullRequest={pullRequest}
        mergeStatus={merge.mergeStatusFor(pullRequest)}
        canRetry={merge.isMergeable(pullRequest)}
        error={action?.error}
        isMobile={isMobile}
        onMerge={() => {
          merge.openMergeConfirmation(pullRequest)
        }}
        onRetry={() => {
          if (action?.status !== 'mergeFailed') return
          onMergeStart()
          merge.retryMerge(action.id)
        }}
      />
      {merge.mergeConfirmationOpen && merge.mergeTarget !== null ? (
        <PullRequestMergeConfirmation
          number={merge.mergeTarget.number}
          repository={`${merge.mergeTarget.owner}/${merge.mergeTarget.repo}`}
          headSha={merge.mergeTarget.expectedHeadSha}
          merging={merge.isMerging(merge.mergeTarget)}
          mobile={isMobile}
          onCancel={merge.closeMergeConfirmation}
          onConfirm={() => {
            onMergeStart()
            merge.confirmMerge()
          }}
        />
      ) : null}
    </>
  )
}
