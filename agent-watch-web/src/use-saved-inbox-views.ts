import { useCallback, useEffect, useMemo, useState } from 'react'

import { filterInboxSessions, parseInboxFilterQuery } from '#inbox-filter'
import {
  readSavedInboxViews,
  SAVED_INBOX_VIEWS_STORAGE_KEY,
  type SavedInboxViewSummary,
  writeSavedInboxViews,
} from '#saved-inbox-views'
import type { Session } from '#types'

export function useSavedInboxViews(
  sessions: readonly Session[],
  normalizedQuery: string,
  setError: (error: string | null) => void,
) {
  const [storageState, setStorageState] = useState(readSavedInboxViews)
  const [saveViewOpen, setSaveViewOpen] = useState(false)
  const [saveViewName, setSaveViewName] = useState('')
  const savedViews = storageState.views

  useEffect(() => {
    const onStorage = (event: StorageEvent) => {
      if (event.key !== SAVED_INBOX_VIEWS_STORAGE_KEY && event.key !== null) {
        return
      }
      setStorageState(readSavedInboxViews())
    }
    window.addEventListener('storage', onStorage)
    return () => {
      window.removeEventListener('storage', onStorage)
    }
  }, [])

  const savedViewSummaries = useMemo<SavedInboxViewSummary[]>(
    () =>
      savedViews.map((savedView) => {
        const matchingSessions = filterInboxSessions(
          sessions,
          parseInboxFilterQuery(savedView.query),
        )
        const hasError = matchingSessions.some(
          (session) => session.kind?.toLocaleLowerCase() === 'error',
        )
        const hasNeedsAction = matchingSessions.some(
          (session) => session.category === 'needs_action',
        )
        return {
          ...savedView,
          count: matchingSessions.length,
          countTone: hasError
            ? 'error'
            : hasNeedsAction
              ? 'needs-action'
              : null,
        }
      }),
    [savedViews, sessions],
  )
  const saveView = useCallback(
    (name: string) => {
      const trimmedName = name.trim()
      if (trimmedName.length === 0 || normalizedQuery.length === 0) return

      const current = readSavedInboxViews()
      if (!current.storageAvailable) {
        setError('Could not save the view.')
        return
      }
      const savedView = {
        id: String(current.views.length),
        name: trimmedName,
        query: normalizedQuery,
      }
      const nextViews = [...current.views, savedView]
      if (!writeSavedInboxViews(nextViews)) {
        setError('Could not save the view.')
        return
      }
      setStorageState({ views: nextViews, storageAvailable: true })
      setSaveViewName('')
      setSaveViewOpen(false)
      setError(null)
    },
    [normalizedQuery, setError],
  )

  const deleteView = useCallback(
    (id: string) => {
      const targetIndex = savedViews.findIndex((view) => view.id === id)
      const target = savedViews[targetIndex]
      if (target === undefined) return false

      const current = readSavedInboxViews()
      if (!current.storageAvailable) {
        setError('Could not delete the view.')
        return false
      }
      const occurrence = savedViews
        .slice(0, targetIndex)
        .filter(
          (view) => view.name === target.name && view.query === target.query,
        ).length
      const matchingIndexes = current.views.flatMap((view, index) =>
        view.name === target.name && view.query === target.query ? [index] : [],
      )
      const indexToDelete = matchingIndexes[occurrence]
      if (indexToDelete === undefined) {
        setStorageState(current)
        return false
      }
      const nextViews = current.views
        .filter((_, index) => index !== indexToDelete)
        .map((view, index) => ({ ...view, id: String(index) }))
      if (!writeSavedInboxViews(nextViews)) {
        setError('Could not delete the view.')
        return false
      }
      setStorageState({ views: nextViews, storageAvailable: true })
      setError(null)
      return true
    },
    [savedViews, setError],
  )

  const selectView = useCallback(
    (id: string) => {
      const savedView = savedViews.find((view) => view.id === id)
      if (savedView === undefined) return null
      setSaveViewOpen(false)
      return savedView.query
    },
    [savedViews],
  )

  return {
    deleteView,
    saveView,
    saveViewName,
    saveViewOpen,
    savedViews,
    savedViewSummaries,
    selectView,
    setSaveViewName,
    setSaveViewOpen,
    storageError: storageState.storageAvailable
      ? null
      : 'Could not load saved views from browser storage.',
  }
}
