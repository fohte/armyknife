import { describe, expect, it } from 'vitest'

import {
  anchorRowsWithOpenItem,
  type InboxPaneDecision,
  type OpenInboxItem,
  resolveInboxPane,
} from '#inbox-item-selection'
import type { InboxItem } from '#inbox-items'
import type { SessionNavigationRow } from '#session-navigation'
import type { Session } from '#types'

function session(id: string): Session {
  return {
    id,
    category: 'needs_action',
    isPaused: false,
    kind: 'Question',
    title: id,
    preview: null,
    elapsedSeconds: 8,
    unread: false,
    task: null,
    repo: 'example/service',
    project: 'sample project',
    parent: null,
    ancestorSessionIds: [],
    pullRequest: null,
  }
}

// The key names the session and the item of it, as in `a:1`.
function item(key: string): InboxItem {
  return {
    key,
    session: session(key.split(':')[0] ?? key),
    waiting: { kind: 'Question', since: '2020-01-01T00:00:00.000Z' },
  }
}

function rows(items: readonly InboxItem[]): SessionNavigationRow[] {
  return items.map((entry) => ({ session: entry.session, groupId: entry.key }))
}

function opened(
  key: string,
  order: readonly string[],
  away = false,
): OpenInboxItem {
  return { item: item(key), order, succeeded: 0, away }
}

type Outcome =
  | { type: 'conversation' }
  | { type: 'empty' }
  | { type: 'item'; key: string; listed: boolean; advanced: boolean }

function outcome(decision: InboxPaneDecision): Outcome {
  return decision.type === 'item'
    ? {
        type: 'item',
        key: decision.open.item.key,
        listed: decision.listed,
        advanced: decision.advanced,
      }
    : decision
}

const listed = (key: string): Outcome => ({
  type: 'item',
  key,
  listed: true,
  advanced: false,
})
const advanced = (key: string): Outcome => ({
  type: 'item',
  key,
  listed: true,
  advanced: true,
})
const left = (key: string): Outcome => ({
  type: 'item',
  key,
  listed: false,
  advanced: false,
})

type Case = {
  keys: string[]
  selected?: { sessionId: string; groupId: string | null } | string
  open?: OpenInboxItem
  succeeded?: number
  sessionIds?: string[]
  // Rows the list holds beside its items.
  otherRows?: SessionNavigationRow[]
  picksFirst?: boolean
  settled?: boolean
}

function resolve({
  keys,
  selected,
  open,
  succeeded = 0,
  sessionIds = ['a', 'b', 'c', 'later'],
  otherRows = [],
  picksFirst = true,
  settled = false,
}: Case) {
  const items = keys.map(item)
  return outcome(
    resolveInboxPane({
      items,
      anchorRows: [...rows(items), ...otherRows],
      sessionIds: new Set(sessionIds),
      selectedId:
        typeof selected === 'string' ? selected : (selected?.sessionId ?? null),
      selectedRow: typeof selected === 'object' ? selected : null,
      open: open ?? null,
      succeededCount: () => succeeded,
      openSettled: settled,
      picksFirst,
    }),
  )
}

const row = (key: string) => ({
  sessionId: key.split(':')[0] ?? key,
  groupId: key,
})

describe('resolveInboxPane', () => {
  it.each<Case & { name: string; expected: Outcome }>([
    {
      name: 'shows the item of the selected session on a phone',
      keys: ['a:1', 'b:1'],
      selected: 'b',
      picksFirst: false,
      expected: listed('b:1'),
    },
    {
      name: 'shows no item on a phone whose selected session has none',
      keys: ['a:1'],
      selected: 'later',
      otherRows: [{ session: session('later'), groupId: null }],
      picksFirst: false,
      expected: { type: 'empty' },
    },
    {
      name: 'does not fall back to the first item on return to a phone screen',
      keys: ['b:1'],
      selected: row('a:1'),
      open: { ...opened('a:1', ['a:1', 'b:1']), away: true },
      picksFirst: false,
      expected: { type: 'empty' },
    },
    {
      name: 'moves on from an ended session on a phone',
      keys: ['b:1'],
      selected: row('a:1'),
      open: opened('a:1', ['a:1', 'b:1']),
      sessionIds: ['b'],
      picksFirst: false,
      expected: advanced('b:1'),
    },
    {
      name: 'opens the first item when nothing is selected',
      keys: ['a:1', 'b:1'],
      expected: listed('a:1'),
    },
    {
      name: 'opens the first item of the session a URL selects',
      keys: ['a:1', 'b:1', 'b:2'],
      selected: 'b',
      expected: listed('b:1'),
    },
    {
      name: 'opens the first item when the selected session has no row',
      keys: ['a:1'],
      selected: 'working',
      expected: listed('a:1'),
    },
    {
      name: 'is empty without items',
      keys: [],
      expected: { type: 'empty' },
    },
    {
      name: 'shows the conversation of a chosen Later row',
      keys: ['a:1'],
      selected: { sessionId: 'later', groupId: null },
      otherRows: [{ session: session('later'), groupId: null }],
      expected: { type: 'conversation' },
    },
    {
      name: 'moves to the following item after an answer',
      keys: ['a:1', 'c:1'],
      selected: row('b:1'),
      open: opened('b:1', ['a:1', 'b:1', 'c:1']),
      succeeded: 1,
      expected: advanced('c:1'),
    },
    {
      name: 'moves to the previous item after answering the last one',
      keys: ['a:1', 'b:1'],
      selected: row('c:1'),
      open: opened('c:1', ['a:1', 'b:1', 'c:1']),
      succeeded: 1,
      expected: advanced('b:1'),
    },
    {
      name: 'moves to the next item of the same session',
      keys: ['a:2', 'b:1'],
      selected: row('a:1'),
      open: opened('a:1', ['a:1', 'a:2', 'b:1']),
      succeeded: 1,
      expected: advanced('a:2'),
    },
    {
      name: 'is empty after answering the only item',
      keys: [],
      selected: row('a:1'),
      open: opened('a:1', ['a:1']),
      succeeded: 1,
      expected: { type: 'empty' },
    },
    {
      name: 'keeps an item that left the list without being settled',
      keys: ['b:1'],
      selected: row('a:1'),
      open: opened('a:1', ['a:1', 'b:1']),
      expected: left('a:1'),
    },
    {
      name: 'moves on from a settled item',
      keys: ['b:1'],
      selected: row('a:1'),
      open: opened('a:1', ['a:1', 'b:1']),
      settled: true,
      expected: advanced('b:1'),
    },
    {
      name: 'keeps an answered item that is still listed',
      keys: ['a:1', 'b:1'],
      selected: row('a:1'),
      open: opened('a:1', ['a:1', 'b:1']),
      succeeded: 1,
      expected: listed('a:1'),
    },
    {
      name: 'moves on when the session is gone',
      keys: ['b:1'],
      selected: row('a:1'),
      open: opened('a:1', ['a:1', 'b:1']),
      sessionIds: ['b'],
      expected: advanced('b:1'),
    },
    {
      name: 'opens the first item on return after the open one left',
      keys: ['b:1', 'c:1'],
      selected: row('a:1'),
      open: opened('a:1', ['b:1', 'a:1', 'c:1'], true),
      expected: listed('b:1'),
    },
  ])('$name', ({ expected, ...input }) => {
    expect(resolve(input)).toEqual(expected)
  })
})

describe('anchorRowsWithOpenItem', () => {
  it.each([
    { name: 'before the following item', order: ['a:1', 'b:1', 'c:1'] },
    { name: 'after the previous item', order: ['a:1', 'c:1', 'b:1'] },
  ])('puts an item that left the list $name', ({ order }) => {
    const items = order.filter((key) => key !== 'b:1').map(item)

    expect(
      anchorRowsWithOpenItem(rows(items), items, opened('b:1', order)),
    ).toEqual(rows(order.map(item)))
  })
})
