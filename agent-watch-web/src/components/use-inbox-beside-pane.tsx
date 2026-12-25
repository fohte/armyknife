import { type ReactNode, useEffect, useLayoutEffect, useRef } from 'react'

import { InboxEmptyPane } from '#components/inbox-empty-pane'
import {
  InboxItemPane,
  type InboxItemPaneProps,
} from '#components/inbox-item-pane'
import type { SessionOperation } from '#session-operations'
import type { Session } from '#types'
import type { InboxItemPaneState } from '#use-inbox-item-pane'

// What the Inbox puts where the conversation would be, and the element around
// it, which has to wrap whatever is shown there.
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
  mobileUpdateNotice,
  onSettledWordChange,
}: {
  onSettledWordChange: NonNullable<InboxItemPaneProps['onSettledWordChange']>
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
  mobileUpdateNotice: ReactNode
}) {
  const contentRef = useRef<HTMLDivElement>(null)
  const itemTitleRef = useRef<HTMLHeadingElement>(null)
  // Tracked from events: a button that disables itself while sending drops the
  // focus before the item leaves.
  const focusInPaneRef = useRef(false)
  useEffect(() => {
    const track = (event: Event) => {
      focusInPaneRef.current =
        event.target instanceof Node &&
        contentRef.current?.contains(event.target) === true
    }
    document.addEventListener('focusin', track, true)
    document.addEventListener('pointerdown', track, true)
    return () => {
      document.removeEventListener('focusin', track, true)
      document.removeEventListener('pointerdown', track, true)
    }
  }, [])
  const itemKey = itemPane?.type === 'item' ? itemPane.item.key : null
  const advanced = itemPane?.type === 'item' && itemPane.advanced
  const shownKeyRef = useRef<string | null>(null)
  useLayoutEffect(() => {
    if (shownKeyRef.current === itemKey) return
    shownKeyRef.current = itemKey
    if (advanced && focusInPaneRef.current) itemTitleRef.current?.focus()
    // What was focused in the previous item does not carry over.
    focusInPaneRef.current =
      contentRef.current?.contains(document.activeElement) === true
  }, [advanced, itemKey])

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
        settled={itemPane.settled}
        onSettledWordChange={onSettledWordChange}
        onPrevious={itemPane.onPrevious}
        onNext={itemPane.onNext}
        onBack={itemPane.onBack}
        notice={mobileUpdateNotice}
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
