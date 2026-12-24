import { type ReactNode, useLayoutEffect, useRef } from 'react'

import { InboxEmptyPane } from '#components/inbox-empty-pane'
import { InboxItemPane } from '#components/inbox-item-pane'
import type { SessionOperation } from '#session-operations'
import type { Session } from '#types'
import type { InboxItemPaneState } from '#use-inbox-item-pane'

// What a desktop Inbox puts where the conversation would be, and the element
// around it, which has to wrap whatever is shown there.
export function useInboxBesidePane({
  itemPane,
  sessions,
  sessionRefreshRevisions,
  composerFocusRequestIdFor,
  onComposerFocusRequestHandled,
  onOpenSessionTab,
  onSelectSession,
  onOpenStarredSession,
  onSelectMessage,
  onClose,
  onOptimisticSessionOperation,
}: {
  itemPane: InboxItemPaneState | null
  sessions: readonly Session[]
  sessionRefreshRevisions: ReadonlyMap<string, number>
  composerFocusRequestIdFor: (sessionId: string) => number | null
  onComposerFocusRequestHandled: (requestId: number) => void
  onOpenSessionTab: ((sessionId: string, tabId: string) => void) | undefined
  onSelectSession: (id: string) => void
  onOpenStarredSession: ((id: string) => void) | undefined
  onSelectMessage: ((sessionId: string, messageId: string) => void) | undefined
  onClose: (sessionId: string) => void
  onOptimisticSessionOperation:
    ((operation: SessionOperation) => void) | undefined
}) {
  const contentRef = useRef<HTMLDivElement>(null)
  const itemTitleRef = useRef<HTMLHeadingElement>(null)
  // Read while rendering, before the commit removes the previous item's content.
  const focusWasInPane =
    contentRef.current?.contains(document.activeElement) === true
  useLayoutEffect(() => {
    if (itemPane?.type === 'item' && itemPane.advanced && focusWasInPane) {
      itemTitleRef.current?.focus()
    }
  })

  let besidePane: ReactNode = null
  if (itemPane?.type === 'empty') {
    besidePane = (
      <InboxEmptyPane
        sessions={sessions}
        onSelectSession={onOpenStarredSession ?? onSelectSession}
      />
    )
  } else if (itemPane?.type === 'item') {
    const { id } = itemPane.item.session
    besidePane = (
      <InboxItemPane
        // Items of one session share its conversation and its reply box.
        key={id}
        item={itemPane.item}
        sessions={sessions}
        position={itemPane.position}
        onPrevious={itemPane.onPrevious}
        onNext={itemPane.onNext}
        refreshKey={sessionRefreshRevisions.get(id) ?? 0}
        titleRef={itemTitleRef}
        composerFocusRequestId={composerFocusRequestIdFor(id)}
        onComposerFocusRequestHandled={onComposerFocusRequestHandled}
        onOpenSessionTab={(sessionId, tabId) => {
          onOpenSessionTab?.(sessionId, tabId)
        }}
        onSelectSession={onSelectSession}
        {...(onSelectMessage === undefined ? {} : { onSelectMessage })}
        onClose={() => {
          onClose(id)
        }}
        {...(onOptimisticSessionOperation === undefined
          ? {}
          : { onOptimisticSessionOperation })}
      />
    )
  }
  return { besidePane, contentRef }
}
