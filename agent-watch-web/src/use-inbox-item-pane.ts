import { useLayoutEffect, useRef } from 'react'

import { useOptionalAsyncActionFeedback } from '#async-action-feedback'
import {
  anchorRowsWithOpenItem,
  inboxItemNeighbours,
  type InboxPaneDecision,
  type OpenInboxItem,
  resolveInboxPane,
} from '#inbox-item-selection'
import type { InboxItem } from '#inbox-items'
import {
  findMergeAction,
  findSessionPullRequest,
  pullRequestIdentity,
} from '#pull-request-merge-action'
import type { useSessionHistory } from '#session-history'
import type { SessionNavigationRow } from '#session-navigation'
import { useSessionOperations } from '#session-operation-context'
import type { Session } from '#types'

type SelectedRow = { sessionId: string; groupId: string | null }

export type InboxItemPaneState =
  | {
      type: 'item'
      item: InboxItem
      position: { number: number; total: number } | null
      onPrevious: (() => void) | undefined
      onNext: (() => void) | undefined
      advanced: boolean
      onMergeStart: () => void
      // Set on a phone, where the item is a screen of its own.
      onBack?: (() => void) | undefined
    }
  | { type: 'conversation' }
  | { type: 'empty' }

// Chooses what the Inbox shows beside its list, or as its item screen on a
// phone, and keeps the selected row in step with it.
export function useInboxItemPane({
  active,
  items,
  anchorRows,
  sessions,
  selectedId,
  selectedRow,
  selectedGroupId,
  selectedVisibleGroupId,
  closableSessions,
  setSelectedRow,
  navigate,
  phoneBack,
}: {
  // Whether the Inbox shows an item pane.
  active: boolean
  // Leaves a phone's item screen. Unset on a desktop.
  phoneBack?: (() => void) | undefined
  items: readonly InboxItem[]
  anchorRows: readonly SessionNavigationRow[]
  sessions: readonly Session[]
  selectedId: string | null
  selectedRow: SelectedRow | null
  selectedGroupId: string | null
  // The listed row for the selection, which the list highlights.
  selectedVisibleGroupId: string | null
  // What `E` can close while no item is shown.
  closableSessions: readonly Session[]
  setSelectedRow: (row: SelectedRow | null) => void
  navigate: ReturnType<typeof useSessionHistory>['navigate']
}) {
  const { succeededCounts } = useSessionOperations()
  const openRef = useRef<OpenInboxItem | null>(null)
  const actions = useOptionalAsyncActionFeedback()?.actions ?? []
  // The items a merge was started for from their own screen.
  const mergeStartedRef = useRef(new Set<string>())
  const mergedFromScreen = ({ key, session, pullRequest }: InboxItem) => {
    if (pullRequest === undefined || !mergeStartedRef.current.has(key)) {
      return false
    }
    const identity = pullRequestIdentity(pullRequest, session.repo)
    const current = sessions.find(({ id }) => id === session.id)
    const latest =
      current === undefined
        ? undefined
        : findSessionPullRequest(current, identity)
    const status = findMergeAction(actions, identity, latest?.headSha)?.status
    return (
      status === 'merged' ||
      status === 'alreadyMerged' ||
      // A merge queue merges it later.
      (status === 'queued' && latest?.state === 'Merged')
    )
  }
  const decision: InboxPaneDecision | null = active
    ? resolveInboxPane({
        items,
        anchorRows,
        sessionIds: new Set(sessions.map(({ id }) => id)),
        selectedId,
        selectedRow,
        open: openRef.current,
        openMerged:
          openRef.current !== null && mergedFromScreen(openRef.current.item),
        succeededCount: (sessionId) => succeededCounts.get(sessionId) ?? 0,
        picksFirst: phoneBack === undefined,
      })
    : null

  const select = (row: SelectedRow | null) => {
    setSelectedRow(row)
    const id = row?.sessionId ?? null
    if (id !== selectedId) {
      navigate((current) => ({ ...current, selectedId: id }), 'replace')
    }
  }
  const open = (item: InboxItem) => {
    select({ sessionId: item.session.id, groupId: item.key })
  }

  useLayoutEffect(() => {
    if (decision === null) {
      if (openRef.current !== null) {
        openRef.current = { ...openRef.current, away: true }
      }
      return
    }
    openRef.current = decision.type === 'item' ? decision.open : null
    if (decision.type === 'empty') {
      if (selectedId !== null) select(null)
    } else if (
      decision.type === 'item' &&
      decision.listed &&
      (selectedRow?.sessionId !== decision.open.item.session.id ||
        selectedRow.groupId !== decision.open.item.key ||
        selectedId !== decision.open.item.session.id)
    ) {
      open(decision.open.item)
    }
  })

  // A phone leaves for its list, which shows its own empty state.
  let pane: InboxItemPaneState | null =
    decision === null || decision.type === 'item' || phoneBack !== undefined
      ? null
      : decision
  // The row the list highlights, which an item that left it no longer has.
  let listSelection = { selectedId, selectedGroupId: selectedVisibleGroupId }
  // Where `j` and `k` move from, and what `E` can close.
  let keyboard = { selectedGroupId, anchorRows, closableSessions }
  if (decision?.type === 'empty') {
    listSelection = { selectedId: null, selectedGroupId: null }
  } else if (decision?.type === 'item') {
    const { item } = decision.open
    const { previous, next } = inboxItemNeighbours(items, decision.open)
    pane = {
      type: 'item',
      item,
      position: decision.listed
        ? {
            number: decision.open.order.indexOf(item.key) + 1,
            total: items.length,
          }
        : null,
      onPrevious:
        previous === undefined
          ? undefined
          : () => {
              open(previous)
            },
      onNext:
        next === undefined
          ? undefined
          : () => {
              open(next)
            },
      advanced: decision.advanced,
      onMergeStart: () => {
        mergeStartedRef.current.add(item.key)
      },
      onBack: phoneBack,
    }
    listSelection = decision.listed
      ? { selectedId: item.session.id, selectedGroupId: item.key }
      : { selectedId: null, selectedGroupId: null }
    keyboard = {
      selectedGroupId: item.key,
      anchorRows: decision.listed
        ? anchorRows
        : anchorRowsWithOpenItem(anchorRows, items, decision.open),
      // The shown item's session, even once no row of it is listed.
      closableSessions: [item.session],
    }
  }

  return { pane, listSelection, keyboard }
}
