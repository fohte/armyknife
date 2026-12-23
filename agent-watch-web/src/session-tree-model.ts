import type { SessionTreeNode } from '#types'

export type SessionTreeViewState = {
  expandedSessionIds: readonly string[]
  focusedSessionId: string
  treeHasFocus: boolean
}

export type VisibleSessionTreeRow = {
  session: SessionTreeNode
  depth: number
  hasChildren: boolean
  isExpanded: boolean
}

function selectedSessionPath(
  byId: ReadonlyMap<string, SessionTreeNode>,
  selectedId: string,
): Set<string> {
  const expanded = new Set([selectedId])
  let current = byId.get(selectedId)
  while (current !== undefined && current.parentId !== null) {
    expanded.add(current.parentId)
    current = byId.get(current.parentId)
  }
  return expanded
}

export function expandSessionAncestors(
  sessions: readonly SessionTreeNode[],
  selectedId: string,
  viewState: SessionTreeViewState,
): SessionTreeViewState {
  const byId = new Map(sessions.map((session) => [session.id, session]))
  const expanded = new Set(viewState.expandedSessionIds)
  for (const id of selectedSessionPath(byId, selectedId)) expanded.add(id)
  if (expanded.size === viewState.expandedSessionIds.length) return viewState
  return { ...viewState, expandedSessionIds: [...expanded] }
}

function childrenByParent(sessions: readonly SessionTreeNode[]) {
  const sessionIds = new Set(sessions.map((session) => session.id))
  const children = new Map<string | null, SessionTreeNode[]>()
  for (const session of sessions) {
    const parentId =
      session.parentId !== null && sessionIds.has(session.parentId)
        ? session.parentId
        : null
    const siblings = children.get(parentId) ?? []
    siblings.push(session)
    children.set(parentId, siblings)
  }
  return children
}

export function defaultExpandedSessionIds(
  sessions: readonly SessionTreeNode[],
  selectedId: string,
): Set<string> {
  const children = childrenByParent(sessions)
  const byId = new Map(sessions.map((session) => [session.id, session]))
  const expanded = selectedSessionPath(byId, selectedId)
  const openDescendants = (id: string) => {
    for (const child of children.get(id) ?? []) {
      expanded.add(id)
      openDescendants(child.id)
    }
  }
  openDescendants(selectedId)
  return expanded
}

export function visibleSessionTreeRows(
  sessions: readonly SessionTreeNode[],
  expandedIds: ReadonlySet<string>,
): VisibleSessionTreeRow[] {
  const children = childrenByParent(sessions)
  const rows: VisibleSessionTreeRow[] = []
  const visit = (session: SessionTreeNode, depth: number) => {
    const childSessions = children.get(session.id) ?? []
    rows.push({
      session,
      depth,
      hasChildren: childSessions.length > 0,
      isExpanded: expandedIds.has(session.id),
    })
    if (expandedIds.has(session.id)) {
      for (const child of childSessions) visit(child, depth + 1)
    }
  }
  for (const root of children.get(null) ?? []) visit(root, 0)
  return rows
}
