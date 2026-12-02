import { expect, it } from 'vitest'

import {
  getLaterPresetShortcut,
  getSessionShortcutAction,
  moveSelection,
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

it('moves the selected row with j and k and keeps selection in bounds', () => {
  const getSelectionResults = () => [
    moveSelection(sessions, 'sample-a', 'j'),
    moveSelection(sessions, 'sample-c', 'k'),
    moveSelection(sessions, 'sample-a', 'k'),
    moveSelection(sessions, 'sample-c', 'j'),
    moveSelection(sessions, null, 'j'),
    moveSelection([], null, 'j'),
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
  const visibleSessions = sessions.slice(0, 2)
  const hidden = session('sample-hidden')
  const hiddenAtEnd = [...visibleSessions, hidden]
  const hiddenAtStart = [hidden, ...visibleSessions]
  const getSelections = () => [
    moveSelection(visibleSessions, hidden.id, 'j', hiddenAtEnd),
    moveSelection(visibleSessions, hidden.id, 'k', hiddenAtStart),
  ]

  expect(getSelections()).toEqual(['sample-b', 'sample-a'])
})

it('maps Later and Board shortcuts separately from row movement', () => {
  const getShortcutResults = () => [
    getSessionShortcutAction('B', true, 'inbox'),
    getSessionShortcutAction('B', true, 'board'),
    getSessionShortcutAction('j', false, 'inbox'),
    getSessionShortcutAction('k', false, 'inbox'),
    getSessionShortcutAction('c', false, 'inbox'),
    getSessionShortcutAction('C', true, 'inbox'),
    getSessionShortcutAction('L', false, 'inbox'),
    getSessionShortcutAction('L', true, 'inbox'),
    getSessionShortcutAction('l', true, 'inbox'),
    getSessionShortcutAction('l', false, 'inbox'),
    getSessionShortcutAction('E', false, 'inbox'),
    getSessionShortcutAction('E', true, 'inbox'),
    getSessionShortcutAction('i', false, 'inbox'),
    getSessionShortcutAction('i', true, 'inbox'),
  ]

  expect(getShortcutResults()).toEqual([
    { type: 'view', view: 'board' },
    { type: 'view', view: 'inbox' },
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
