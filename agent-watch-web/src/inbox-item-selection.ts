import type { InboxItem } from '#inbox-items'
import type { SessionNavigationRow } from '#session-navigation'

export type OpenInboxItem = {
  item: InboxItem
  // The keys of the listed items in their order, when this one was last listed.
  order: readonly string[]
  // How many operations on the session had succeeded when the item was opened.
  succeeded: number
  // Whether the Inbox has been left since the item was opened.
  away: boolean
}

export type InboxPaneDecision =
  | {
      type: 'item'
      open: OpenInboxItem
      // False for an item that left the list and is still shown.
      listed: boolean
      // Whether it replaced an item that left the list.
      advanced: boolean
    }
  | { type: 'conversation' }
  | { type: 'empty' }

// The listed items before and after the open one, in the order it was in.
export function inboxItemNeighbours(
  items: readonly InboxItem[],
  { item, order }: Pick<OpenInboxItem, 'item' | 'order'>,
) {
  const listed = new Map(items.map((entry) => [entry.key, entry]))
  const index = order.indexOf(item.key)
  const nearest = (keys: readonly string[]) =>
    keys.map((key) => listed.get(key)).find((entry) => entry !== undefined)
  return {
    previous: nearest(order.slice(0, index).reverse()),
    next: nearest(order.slice(index + 1)),
  }
}

// What the Inbox shows beside its list, or as its item screen on a phone.
export function resolveInboxPane({
  items,
  anchorRows,
  sessionIds,
  selectedId,
  selectedRow,
  open,
  succeededCount,
  openSettled = false,
  typingSinceSend = false,
  picksFirst,
}: {
  // The listed items, in the order of the list.
  items: readonly InboxItem[]
  // Every row the list holds, folded ones included.
  anchorRows: readonly SessionNavigationRow[]
  // Every session, whether or not the list shows it.
  sessionIds: ReadonlySet<string>
  selectedId: string | null
  selectedRow: { sessionId: string; groupId: string | null } | null
  open: OpenInboxItem | null
  succeededCount: (sessionId: string) => number
  // Whether nothing is left to do for the open item, wherever that was done.
  openSettled?: boolean
  // Whether something typed since the latest send is still being typed, which
  // keeps the success of that send from moving on.
  typingSinceSend?: boolean
  // Whether to fall back to the first item or a conversation, as beside a list.
  // Moving on from an open item happens either way.
  picksFirst: boolean
}): InboxPaneDecision {
  const listed = new Map(items.map((item) => [item.key, item]))
  const show = (item: InboxItem, advanced = false): InboxPaneDecision => ({
    type: 'item',
    listed: true,
    advanced,
    open: {
      item,
      order: items.map(({ key }) => key),
      succeeded:
        open?.item.key === item.key
          ? open.succeeded
          : succeededCount(item.session.id),
      away: false,
    },
  })
  const showFirst = (): InboxPaneDecision => {
    const first = items[0]
    return first === undefined ? { type: 'empty' } : show(first)
  }
  const own = items.find((item) => item.session.id === selectedId)
  const showDefault = (): InboxPaneDecision => {
    if (picksFirst) return showFirst()
    return own === undefined ? { type: 'empty' } : show(own)
  }

  // `undefined` while no row of the selected session has been chosen.
  const chosen =
    selectedRow !== null && selectedRow.sessionId === selectedId
      ? selectedRow.groupId
      : undefined
  if (
    chosen !== undefined &&
    anchorRows.some(
      (row) => row.session.id === selectedId && row.groupId === chosen,
    )
  ) {
    const item = chosen === null ? undefined : listed.get(chosen)
    if (item !== undefined) return show(item)
    if (picksFirst) return { type: 'conversation' }
  }

  if (
    open !== null &&
    open.item.session.id === selectedId &&
    (chosen === undefined || chosen === open.item.key)
  ) {
    const current = listed.get(open.item.key)
    if (current !== undefined) return show(current)
    if (open.away) return showDefault()
    // Leaving the list alone does not move on: the item may still be answered.
    if (
      !openSettled &&
      sessionIds.has(selectedId) &&
      (typingSinceSend || succeededCount(selectedId) <= open.succeeded)
    ) {
      return { type: 'item', open, listed: false, advanced: false }
    }
    const { previous, next } = inboxItemNeighbours(items, open)
    const target = next ?? previous ?? items[0]
    return target === undefined ? { type: 'empty' } : show(target, true)
  }

  if (own !== undefined) return show(own)
  return picksFirst && anchorRows.some((row) => row.session.id === selectedId)
    ? { type: 'conversation' }
    : showDefault()
}

// The rows with the open item put back where it was, so that moving from an item
// that left the list starts from its old place.
export function anchorRowsWithOpenItem(
  anchorRows: readonly SessionNavigationRow[],
  items: readonly InboxItem[],
  open: OpenInboxItem,
): readonly SessionNavigationRow[] {
  const { previous, next } = inboxItemNeighbours(items, open)
  const indexOfItem = (item: InboxItem) =>
    anchorRows.findIndex((row) => row.groupId === item.key)
  const index =
    next !== undefined
      ? indexOfItem(next)
      : previous !== undefined
        ? indexOfItem(previous) + 1
        : 0
  return anchorRows.toSpliced(index, 0, {
    session: open.item.session,
    groupId: open.item.key,
  })
}
