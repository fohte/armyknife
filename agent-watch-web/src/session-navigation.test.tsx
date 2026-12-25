import { expect, it } from 'vitest'

import {
  getLaterPresetShortcut,
  getSessionShortcutAction,
  moveSessionNavigationRow,
} from '#session-navigation'
import type { Session } from '#types'

function session(id: string): Session {
  return {
    id,
    category: 'needs_action',
    isPaused: false,
    kind: 'Question',
    title: 'Review a request',
    preview: 'Please choose a retry policy.',
    elapsedSeconds: 10,
    unread: true,
    task: null,
    repo: 'example/service',
    project: 'sample project',
    ancestorSessionIds: [],
    parent: null,
    pullRequest: null,
  }
}

const sessions = [session('sample-a'), session('sample-b'), session('sample-c')]
const rows = sessions.map((session) => ({ session, groupId: null }))

it('moves the selected row with j and k and keeps selection in bounds', () => {
  const getSelectionResults = () => [
    moveSessionNavigationRow(rows, 'sample-a', null, 'j')?.session.id ?? null,
    moveSessionNavigationRow(rows, 'sample-c', null, 'k')?.session.id ?? null,
    moveSessionNavigationRow(rows, 'sample-a', null, 'k')?.session.id ?? null,
    moveSessionNavigationRow(rows, 'sample-c', null, 'j')?.session.id ?? null,
    moveSessionNavigationRow(rows, null, null, 'j')?.session.id ?? null,
    moveSessionNavigationRow([], null, null, 'j')?.session.id ?? null,
  ]

  expect(getSelectionResults()).toEqual([
    'sample-b',
    'sample-b',
    'sample-a',
    'sample-c',
    'sample-a',
    null,
  ])
})

it('clamps hidden selections to the edge in the direction of movement', () => {
  const visibleRows = rows.slice(0, 2)
  const hidden = session('sample-hidden')
  const hiddenRow = { session: hidden, groupId: null }
  const hiddenAtEnd = [...visibleRows, hiddenRow]
  const hiddenAtStart = [hiddenRow, ...visibleRows]
  const getSelections = () => [
    moveSessionNavigationRow(visibleRows, hidden.id, null, 'j', hiddenAtEnd)
      ?.session.id ?? null,
    moveSessionNavigationRow(visibleRows, hidden.id, null, 'k', hiddenAtStart)
      ?.session.id ?? null,
  ]

  expect(getSelections()).toEqual(['sample-b', 'sample-a'])
})

it('maps Later shortcuts separately from row movement', () => {
  const getShortcutResults = () => [
    getSessionShortcutAction('B', true),
    getSessionShortcutAction('j', false),
    getSessionShortcutAction('k', false),
    getSessionShortcutAction('c', false),
    getSessionShortcutAction('C', true),
    getSessionShortcutAction('L', false),
    getSessionShortcutAction('L', true),
    getSessionShortcutAction('l', true),
    getSessionShortcutAction('l', false),
    getSessionShortcutAction('E', false),
    getSessionShortcutAction('E', true),
    getSessionShortcutAction('i', false),
    getSessionShortcutAction('i', true),
  ]

  expect(getShortcutResults()).toEqual([
    null,
    { type: 'move', key: 'j' },
    { type: 'move', key: 'k' },
    { type: 'new-session' },
    null,
    { type: 'later' },
    { type: 'later' },
    { type: 'later' },
    { type: 'later' },
    { type: 'close' },
    null,
    { type: 'focus-composer' },
    null,
  ])
})

it('maps menu number keys to the five Later presets', () => {
  expect(['1', '2', '3', '4', '5', '6'].map(getLaterPresetShortcut)).toEqual([
    'one_hour',
    'this_evening',
    'tomorrow',
    'next_week',
    'until_it_changes',
    null,
  ])
})
