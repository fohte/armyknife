import { useLayoutEffect, useRef } from 'react'

import { useOptionalAsyncActionFeedback } from '#async-action-feedback'
import {
  anchorRowsWithOpenItem,
  inboxItemNeighbours,
  type InboxPaneDecision,
  type OpenInboxItem,
  resolveInboxPane,
} from '#inbox-item-selection'
import { type InboxItem, stillWaitsFor } from '#inbox-items'
import {
  findItemPullRequest,
  findMergeAction,
  pullRequestIdentity,
} from '#pull-request-merge-action'
import type { useSessionHistory } from '#session-history'
import type { SessionNavigationRow } from '#session-navigation'
import { useSessionOperations } from '#session-operation-context'
import type { Session } from '#types'
import { useTypingInItem } from '#use-typing-in-item'

type SelectedRow = { sessionId: string; groupId: string | null }

export type InboxItemPaneState =
  | {
      type: 'item'
      item: InboxItem
      position: { number: number; total: number } | null
      onPrevious: (() => void) | undefined
      onNext: (() => void) | undefined
      advanced: boolean
      // Nothing is left to do for the item, which is still shown.
      settled: boolean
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
  const typing = useTypingInItem()
  // Whether nothing is left to do for the item, wherever that was done.
  const isSettled = (item: InboxItem) => {
    const { key, session, pullRequest } = item
    if (pullRequest === undefined) {
      const current = sessions.find(({ id }) => id === session.id)
      return current !== undefined && !stillWaitsFor(current, key)
    }
    const latest = findItemPullRequest(sessions, item)?.pullRequest
    const status = findMergeAction(
      actions,
      pullRequestIdentity(pullRequest, session.repo),
      latest?.headSha,
    )?.status
    return (
      latest?.state === 'Merged' ||
      status === 'merged' ||
      status === 'alreadyMerged'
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
        openSettled:
          typing === 'none' &&
          openRef.current !== null &&
          isSettled(openRef.current.item),
        succeededCount: (sessionId) => succeededCounts.get(sessionId) ?? 0,
        typingSinceSend: typing === 'typed',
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
  // The row the list highlights, which an item that left it no longer has,
  // unless it was settled: then the list keeps its row.
  let listSelection: {
    selectedId: string | null
    selectedGroupId: string | null
    settledRow?: InboxItem
  } = { selectedId, selectedGroupId: selectedVisibleGroupId }
  // Where `j` and `k` move from, and what `E` can close.
  let keyboard = { selectedGroupId, anchorRows, closableSessions }
  if (decision?.type === 'empty') {
    listSelection = { selectedId: null, selectedGroupId: null }
  } else if (decision?.type === 'item') {
    const { item } = decision.open
    const { previous, next } = inboxItemNeighbours(items, decision.open)
    // Not every item that left the list is settled: it may only be put off.
    const settled = !decision.listed && isSettled(item)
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
      settled,
      onBack: phoneBack,
    }
    listSelection =
      decision.listed || settled
        ? {
            selectedId: item.session.id,
            selectedGroupId: item.key,
            ...(settled ? { settledRow: item } : {}),
          }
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
