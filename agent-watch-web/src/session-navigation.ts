import type { Session } from '#types'

export type SessionView = 'inbox' | 'board'

export type SessionNavigationRow = {
  session: Session
  groupId: string | null
}

export type SessionShortcutAction =
  | { type: 'move'; key: 'j' | 'k' }
  | { type: 'view'; view: SessionView }
  | { type: 'new-session' }
  | { type: 'focus-composer' }
  | { type: 'later' }
  | { type: 'close' }
  | null

export const LATER_PRESET_OPTIONS = [
  { preset: 'one_hour', label: 'In 1 hour', key: '1' },
  { preset: 'this_evening', label: 'This evening', key: '2' },
  { preset: 'tomorrow', label: 'Tomorrow', key: '3' },
  { preset: 'next_week', label: 'Next week', key: '4' },
  {
    preset: 'until_it_changes',
    label: 'Until it changes',
    key: '5',
  },
] as const

export type LaterPreset = (typeof LATER_PRESET_OPTIONS)[number]['preset']
export type LaterPresetTimes = Record<
  LaterPreset,
  { when: string; deadline: string | null }
>

export function getSessionShortcutAction(
  key: string,
  shiftKey: boolean,
  currentView: SessionView,
): SessionShortcutAction {
  if (shiftKey && key.toLowerCase() === 'b') {
    return {
      type: 'view',
      view: currentView === 'inbox' ? 'board' : 'inbox',
    }
  }

  if (!shiftKey && key.toLowerCase() === 'c') {
    return { type: 'new-session' }
  }

  if (key.toLowerCase() === 'l') {
    return { type: 'later' }
  }

  if (!shiftKey && key.toLowerCase() === 'e') {
    return { type: 'close' }
  }

  if (!shiftKey && key.toLowerCase() === 'i') {
    return { type: 'focus-composer' }
  }

  if (!shiftKey && (key === 'j' || key === 'k')) {
    return { type: 'move', key }
  }

  return null
}

export function getLaterPresetShortcut(key: string): LaterPreset | null {
  return (
    LATER_PRESET_OPTIONS.find((option) => option.key === key)?.preset ?? null
  )
}

export function moveSelection(
  sessions: readonly Session[],
  selectedId: string | null,
  key: 'j' | 'k',
  navigationAnchorSessions: readonly Session[] = sessions,
): string | null {
  if (sessions.length === 0) {
    return null
  }

  const currentIndex = sessions.findIndex(
    (session) => session.id === selectedId,
  )
  if (currentIndex < 0) {
    const anchorIndex = navigationAnchorSessions.findIndex(
      (session) => session.id === selectedId,
    )
    if (anchorIndex < 0) return sessions[0]?.id ?? null

    const visibleSessionIds = new Set(sessions.map((session) => session.id))
    const adjacentSession =
      key === 'j'
        ? navigationAnchorSessions
            .slice(anchorIndex + 1)
            .find((session) => visibleSessionIds.has(session.id))
        : navigationAnchorSessions
            .slice(0, anchorIndex)
            .reverse()
            .find((session) => visibleSessionIds.has(session.id))
    if (adjacentSession !== undefined) return adjacentSession.id

    return key === 'j'
      ? (sessions[sessions.length - 1]?.id ?? null)
      : (sessions[0]?.id ?? null)
  }

  const offset = key === 'j' ? 1 : -1
  const nextIndex = Math.max(
    0,
    Math.min(sessions.length - 1, currentIndex + offset),
  )

  return sessions[nextIndex]?.id ?? null
}

export function sessionNavigationRowKey(row: SessionNavigationRow) {
  return JSON.stringify([row.session.id, row.groupId])
}

export function moveSessionNavigationRow(
  rows: readonly SessionNavigationRow[],
  selectedId: string | null,
  selectedGroupId: string | null,
  key: 'j' | 'k',
  navigationAnchorRows: readonly SessionNavigationRow[] = rows,
): SessionNavigationRow | null {
  if (rows.length === 0) return null

  const currentIndex = rows.findIndex(
    (row) => row.session.id === selectedId && row.groupId === selectedGroupId,
  )
  if (currentIndex >= 0) {
    const offset = key === 'j' ? 1 : -1
    const nextIndex = Math.max(
      0,
      Math.min(rows.length - 1, currentIndex + offset),
    )
    return rows[nextIndex] ?? null
  }

  const anchorIndex = navigationAnchorRows.findIndex(
    (row) => row.session.id === selectedId && row.groupId === selectedGroupId,
  )
  const fallbackAnchorIndex =
    anchorIndex >= 0
      ? anchorIndex
      : navigationAnchorRows.findIndex((row) => row.session.id === selectedId)
  if (fallbackAnchorIndex < 0) return rows[0] ?? null

  const offset = key === 'j' ? 1 : -1
  const visibleRowKeys = new Set(rows.map(sessionNavigationRowKey))
  const adjacentRow =
    offset > 0
      ? navigationAnchorRows
          .slice(fallbackAnchorIndex + 1)
          .find((anchorRow) =>
            visibleRowKeys.has(sessionNavigationRowKey(anchorRow)),
          )
      : navigationAnchorRows
          .slice(0, fallbackAnchorIndex)
          .reverse()
          .find((anchorRow) =>
            visibleRowKeys.has(sessionNavigationRowKey(anchorRow)),
          )
  if (adjacentRow !== undefined) return adjacentRow

  return offset > 0 ? (rows[rows.length - 1] ?? null) : (rows[0] ?? null)
}
