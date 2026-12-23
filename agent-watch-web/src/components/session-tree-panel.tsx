import '#components/session-tree-panel.css'
import '#components/session-row.css'

import type { KeyboardEvent } from 'react'
import { useEffect, useMemo, useRef, useState } from 'react'

import { SessionElapsedStartedAtProvider } from '#components/session-elapsed-context'
import { SessionAge } from '#components/session-row'
import { SessionStatus } from '#components/session-status'
import {
  defaultExpandedSessionIds,
  type SessionTreeViewState,
  visibleSessionTreeRows,
} from '#session-tree-model'
import type { SessionTreeNode } from '#types'

type SessionTreePanelProps = {
  sessions: readonly SessionTreeNode[]
  selectedSessionId: string
  onSelectSession: (id: string) => void
  size?: 'desktop' | 'phone'
  viewState?: SessionTreeViewState | null
  // Whether mounting returns the focus the tree had.
  restoreFocus?: boolean
  onViewStateChange?: (state: SessionTreeViewState) => void
}

export function SessionTreePanel({
  sessions,
  selectedSessionId,
  onSelectSession,
  size = 'desktop',
  viewState: controlledViewState,
  restoreFocus = true,
  onViewStateChange,
}: SessionTreePanelProps) {
  const treeRef = useRef<HTMLDivElement>(null)
  const [treeReceivedAt, setTreeReceivedAt] = useState(() => Date.now())
  const [localViewState, setLocalViewState] = useState<SessionTreeViewState>(
    () => ({
      expandedSessionIds: [
        ...defaultExpandedSessionIds(sessions, selectedSessionId),
      ],
      focusedSessionId: selectedSessionId,
      treeHasFocus: false,
    }),
  )
  const viewState = controlledViewState ?? localViewState
  const viewStateRef = useRef(viewState)
  viewStateRef.current = viewState
  const expandedIds = useMemo(
    () => new Set(viewState.expandedSessionIds),
    [viewState.expandedSessionIds],
  )
  const focusedId = viewState.focusedSessionId
  const rows = useMemo(
    () => visibleSessionTreeRows(sessions, expandedIds),
    [expandedIds, sessions],
  )
  useEffect(() => {
    setTreeReceivedAt(Date.now())
  }, [sessions])

  const restoreFocusRef = useRef(restoreFocus)
  useEffect(() => {
    // The tree is part of a scrolling column, which focusing must not move.
    if (restoreFocusRef.current && viewState.treeHasFocus) {
      treeRef.current?.focus({ preventScroll: true })
    }
  }, [viewState.treeHasFocus])

  const updateViewState = (
    update: (current: SessionTreeViewState) => SessionTreeViewState,
  ) => {
    const current = viewStateRef.current
    const next = update(current)
    if (next === current) return
    viewStateRef.current = next
    if (controlledViewState == null) setLocalViewState(next)
    onViewStateChange?.(next)
  }
  const updateFocus = (id: string) => {
    updateViewState((current) => ({
      ...current,
      focusedSessionId: id,
      treeHasFocus: true,
    }))
    treeRef.current?.focus({ preventScroll: true })
    treeRef.current?.children[
      rows.findIndex((row) => row.session.id === id)
    ]?.scrollIntoView({ block: 'nearest' })
  }
  const updateTreeFocus = (treeHasFocus: boolean) => {
    updateViewState((current) =>
      current.treeHasFocus === treeHasFocus
        ? current
        : { ...current, treeHasFocus },
    )
  }
  const toggleExpanded = (id: string) => {
    updateViewState((current) => {
      const expanded = new Set(current.expandedSessionIds)
      if (expanded.has(id)) expanded.delete(id)
      else expanded.add(id)
      return { ...current, expandedSessionIds: [...expanded] }
    })
  }
  const handleKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.target !== treeRef.current) return
    const currentIndex = rows.findIndex((row) => row.session.id === focusedId)
    const currentRow = rows[currentIndex]
    if (event.key === 'j' || event.key === 'k') {
      event.preventDefault()
      const nextIndex = Math.min(
        rows.length - 1,
        Math.max(0, currentIndex + (event.key === 'j' ? 1 : -1)),
      )
      const next = rows[nextIndex]
      if (next !== undefined) updateFocus(next.session.id)
      return
    }
    if (currentRow === undefined) return
    if (event.key === 'ArrowLeft') {
      event.preventDefault()
      if (currentRow.hasChildren && currentRow.isExpanded) {
        toggleExpanded(currentRow.session.id)
      } else if (currentRow.session.parentId !== null) {
        const parent = rows.find(
          (row) => row.session.id === currentRow.session.parentId,
        )
        if (parent !== undefined) updateFocus(parent.session.id)
      }
      return
    }
    if (event.key === 'ArrowRight') {
      event.preventDefault()
      if (currentRow.hasChildren && !currentRow.isExpanded) {
        toggleExpanded(currentRow.session.id)
      } else {
        const child = rows.find(
          (row) => row.session.parentId === currentRow.session.id,
        )
        if (child !== undefined) updateFocus(child.session.id)
      }
      return
    }
    if (event.key === 'Enter') {
      event.preventDefault()
      if (currentRow.session.isActive) {
        onSelectSession(currentRow.session.id)
      }
    }
  }

  const inset = size === 'phone' ? 16 : 0

  return (
    <SessionElapsedStartedAtProvider value={treeReceivedAt}>
      <div
        ref={treeRef}
        className="session-tree-list"
        data-size={size}
        role="tree"
        tabIndex={0}
        aria-label="Session tree"
        aria-activedescendant={`session-tree-row-${focusedId}`}
        onFocus={() => {
          updateTreeFocus(true)
        }}
        onBlur={(event) => {
          const nextTarget = event.relatedTarget
          if (
            nextTarget !== null &&
            !event.currentTarget.contains(nextTarget)
          ) {
            updateTreeFocus(false)
          }
        }}
        onKeyDown={handleKeyDown}
      >
        {rows.map((row) => {
          const { session } = row
          return (
            <div
              key={session.id}
              id={`session-tree-row-${session.id}`}
              className={`session-tree-row${session.id === selectedSessionId ? ' is-current' : ''}${session.id === focusedId ? ' is-focused' : ''}${session.isActive ? '' : ' is-ended'}${session.category === 'done' ? ' is-done' : ''}`}
              role="treeitem"
              aria-level={row.depth + 1}
              aria-expanded={row.hasChildren ? row.isExpanded : undefined}
              aria-selected={session.id === selectedSessionId}
              style={{
                paddingLeft: `${String(row.depth * 16 + inset)}px`,
              }}
              onClick={() => {
                updateFocus(session.id)
                if (session.isActive) onSelectSession(session.id)
              }}
            >
              {row.hasChildren ? (
                <button
                  type="button"
                  className="session-tree-caret"
                  aria-label={`${row.isExpanded ? 'Collapse' : 'Expand'} ${session.title}`}
                  data-tree-caret=""
                  tabIndex={-1}
                  onClick={(event) => {
                    event.stopPropagation()
                    updateFocus(session.id)
                    toggleExpanded(session.id)
                  }}
                >
                  {row.isExpanded ? '▾' : '▸'}
                </button>
              ) : (
                <span className="session-tree-caret-space" aria-hidden="true" />
              )}
              <span className="session-tree-link">
                <SessionStatus session={session} />
                <span className="session-tree-title" title={session.title}>
                  {session.title}
                </span>
                <SessionAge
                  elapsedSeconds={session.elapsedSeconds}
                  sessionId={session.id}
                />
              </span>
            </div>
          )
        })}
      </div>
    </SessionElapsedStartedAtProvider>
  )
}
