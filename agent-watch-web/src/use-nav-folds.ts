import { Result } from 'neverthrow'
import { useEffect, useState } from 'react'

import type { Session } from '#types'

const STORAGE_KEY = 'agent-watch-web:nav-folds'

type StoredFolds = {
  repositories: string[]
  // Parents folded by hand.
  parents: string[]
  // Parents unfolded by hand.
  openedParents: string[]
}

export type NavFolds = {
  collapsedRepositories: ReadonlySet<string>
  parentFolds: ReadonlyMap<string, boolean>
  expandedMores: ReadonlySet<string>
  toggleRepository: (key: string) => void
  setParentCollapsed: (sessionId: string, collapsed: boolean) => void
  toggleMore: (key: string) => void
}

function strings(value: unknown) {
  return Array.isArray(value)
    ? value.filter((item): item is string => typeof item === 'string')
    : []
}

function readStoredFolds(): StoredFolds {
  const value = Result.fromThrowable((): unknown =>
    JSON.parse(window.localStorage.getItem(STORAGE_KEY) ?? 'null'),
  )().unwrapOr(null)
  const record = typeof value === 'object' && value !== null ? value : {}
  return {
    repositories: strings(
      'repositories' in record ? record.repositories : null,
    ),
    parents: strings('parents' in record ? record.parents : null),
    openedParents: strings(
      'openedParents' in record ? record.openedParents : null,
    ),
  }
}

// Without storage, the folds last until the page is reloaded.
function writeStoredFolds(folds: StoredFolds) {
  Result.fromThrowable(() => {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(folds))
  })().unwrapOr(undefined)
}

function toggled(values: Iterable<string>, value: string) {
  const next = new Set(values)
  if (!next.delete(value)) next.add(value)
  return next
}

// Held outside the navigation, which a phone unmounts when it is closed.
export function useNavFolds(
  sessions: readonly Session[],
  openSessionId: string | undefined,
  loaded: boolean,
): NavFolds {
  const [folds, setFolds] = useState(readStoredFolds)
  const [expandedMores, setExpandedMores] = useState<ReadonlySet<string>>(
    () => new Set(),
  )
  const save = (next: StoredFolds) => {
    setFolds(next)
    writeStoredFolds(next)
  }

  useEffect(() => {
    // The list is empty until the first snapshot arrives.
    if (!loaded) return
    const listed = new Set(
      sessions
        .filter(
          (session) => session.isEnded !== true || session.id === openSessionId,
        )
        .map((session) => session.id),
    )
    const parents = folds.parents.filter((id) => listed.has(id))
    const openedParents = folds.openedParents.filter((id) => listed.has(id))
    if (
      parents.length !== folds.parents.length ||
      openedParents.length !== folds.openedParents.length
    ) {
      save({ ...folds, parents, openedParents })
    }
  }, [sessions, loaded])

  return {
    collapsedRepositories: new Set(folds.repositories),
    parentFolds: new Map([
      ...folds.openedParents.map((id) => [id, false] as const),
      ...folds.parents.map((id) => [id, true] as const),
    ]),
    expandedMores,
    toggleRepository: (key) => {
      save({
        ...folds,
        repositories: [...toggled(folds.repositories, key)],
      })
    },
    setParentCollapsed: (sessionId, collapsed) => {
      const others = (ids: string[]) => ids.filter((id) => id !== sessionId)
      const parents = others(folds.parents)
      const openedParents = others(folds.openedParents)
      ;(collapsed ? parents : openedParents).push(sessionId)
      save({ ...folds, parents, openedParents })
    },
    toggleMore: (key) => {
      setExpandedMores((current) => toggled(current, key))
    },
  }
}
