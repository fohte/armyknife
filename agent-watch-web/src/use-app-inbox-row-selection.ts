import { useState } from 'react'

import { laterSessionGroupIds } from '#inbox-later-groups'
import type { SessionNavigationRow } from '#session-navigation'
import type { Session } from '#types'

type SelectedInboxRow = {
  sessionId: string
  groupId: string | null
}

export function useAppInboxRowSelection({
  sessions,
  selectedId,
  navigationRows,
}: {
  sessions: readonly Session[]
  selectedId: string | null
  navigationRows: readonly SessionNavigationRow[]
}) {
  const [selectedInboxRow, setSelectedInboxRow] =
    useState<SelectedInboxRow | null>(null)
  const selectedSession = sessions.find((session) => session.id === selectedId)
  const rememberedGroupId =
    selectedInboxRow?.sessionId === selectedId &&
    selectedInboxRow.groupId !== null &&
    selectedSession !== undefined &&
    // A folded Later group has no listed row, but stays the selected one.
    (laterSessionGroupIds(selectedSession).includes(selectedInboxRow.groupId) ||
      navigationRows.some(
        (row) =>
          row.session.id === selectedId &&
          row.groupId === selectedInboxRow.groupId,
      ))
      ? selectedInboxRow.groupId
      : null
  const selectedVisibleRow =
    navigationRows.find(
      (row) =>
        row.session.id === selectedId && row.groupId === rememberedGroupId,
    ) ?? navigationRows.find((row) => row.session.id === selectedId)
  const selectedGroupId =
    rememberedGroupId ?? selectedVisibleRow?.groupId ?? null
  const selectedVisibleGroupId = selectedVisibleRow?.groupId ?? null

  return {
    selectedSession,
    selectedGroupId,
    selectedVisibleGroupId,
    selectedInboxRow,
    setSelectedInboxRow,
  }
}
