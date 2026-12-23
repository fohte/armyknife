import type { Session } from '#types'

const STALE_AGE_SECONDS = 3 * 24 * 60 * 60

export type NavRow =
  | {
      type: 'session'
      session: Session
      depth: number
      hasChildren: boolean
      collapsed: boolean
    }
  | { type: 'more'; key: string; depth: number; count: number }
  | { type: 'less'; key: string; depth: number }

export type NavRepository = {
  key: string
  label: string
  needsActionCount: number
  collapsed: boolean
  rows: NavRow[]
}

export type NavSessionTreeOptions = {
  sessions: readonly Session[]
  openSession: Session | undefined
  ageSeconds: (session: Session) => number
  collapsedRepositories: ReadonlySet<string>
  // Parents the user has folded (true) or unfolded (false) by hand.
  parentFolds: ReadonlyMap<string, boolean>
  expandedMores: ReadonlySet<string>
}

type NavNode = {
  session: Session
  // Ended, listed only while its conversation is open.
  ghost: boolean
  children: NavNode[]
  rank: number
  age: number
  fresh: boolean
  // Holds, itself included, a Needs action session that "N more" does not fold.
  asking: boolean
  size: number
}

const CATEGORY_RANK: Record<Session['category'], number> = {
  needs_action: 0,
  in_progress: 1,
  waiting: 2,
  later: 3,
  done: 4,
}

function asEnded(session: Session): Session {
  return { ...session, category: 'done', unread: false }
}

function isListed(session: Session) {
  return session.isEnded !== true
}

function visibleSessions(
  sessions: readonly Session[],
  openSession: Session | undefined,
) {
  const visible = sessions.filter(
    (session) => isListed(session) || session.id === openSession?.id,
  )
  if (
    openSession !== undefined &&
    !visible.some((session) => session.id === openSession.id)
  ) {
    visible.push({ ...openSession, isEnded: true })
  }
  return visible
}

export function navStarredSessions(
  sessions: readonly Session[],
  openSession: Session | undefined,
): Session[] {
  return visibleSessions(sessions, openSession)
    .filter((session) => session.isToday === true)
    .map((session) => (isListed(session) ? session : asEnded(session)))
}

function compareNodes(left: NavNode, right: NavNode) {
  return (
    left.rank - right.rank ||
    left.age - right.age ||
    left.session.id.localeCompare(right.session.id, 'en')
  )
}

function buildRoots(
  sessions: readonly Session[],
  ageSeconds: (session: Session) => number,
): NavNode[] {
  const nodes = new Map<string, NavNode>(
    sessions.map((session) => {
      const ghost = !isListed(session)
      return [
        session.id,
        {
          session: ghost ? asEnded(session) : session,
          ghost,
          children: [],
          rank: CATEGORY_RANK.done,
          age: Infinity,
          fresh: false,
          asking: false,
          size: 0,
        },
      ]
    }),
  )
  const roots: NavNode[] = []
  for (const node of nodes.values()) {
    const parentId = node.session.ancestorSessionIds.findLast((id) =>
      nodes.has(id),
    )
    const parent = parentId === undefined ? undefined : nodes.get(parentId)
    if (parent === undefined) roots.push(node)
    else parent.children.push(node)
  }

  const summarize = (node: NavNode) => {
    node.children.forEach(summarize)
    const age = node.ghost ? Infinity : ageSeconds(node.session)
    node.rank = Math.min(
      // A category this build does not know sorts with Done.
      CATEGORY_RANK[node.session.category] ?? CATEGORY_RANK.done,
      ...node.children.map((child) => child.rank),
    )
    node.age = Math.min(age, ...node.children.map((child) => child.age))
    node.fresh = node.age < STALE_AGE_SECONDS
    node.asking =
      (node.fresh && node.session.category === 'needs_action') ||
      node.children.some((child) => child.asking)
    node.size = node.children.reduce(
      (size, child) => size + child.size,
      node.ghost ? 0 : 1,
    )
    node.children.sort(compareNodes)
  }
  roots.forEach(summarize)
  return roots.sort(compareNodes)
}

function findNode(
  nodes: readonly NavNode[],
  id: string | undefined,
): NavNode | undefined {
  for (const node of nodes) {
    if (node.session.id === id) return node
    const found = findNode(node.children, id)
    if (found !== undefined) return found
  }
  return undefined
}

// The open session on its own, for a place that hides it.
function openRow(node: NavNode, depth: number): NavRow {
  return {
    type: 'session',
    session: node.session,
    depth,
    hasChildren: false,
    collapsed: false,
  }
}

function siblingRows(
  nodes: readonly NavNode[],
  depth: number,
  moreKey: string,
  showAll: boolean,
  options: NavSessionTreeOptions,
): NavRow[] {
  const hidden = showAll ? [] : nodes.filter((node) => !node.fresh)
  const hiddenSize = hidden.reduce((size, node) => size + node.size, 0)
  const expanded = options.expandedMores.has(moreKey)
  const rows = nodes
    .filter((node) => expanded || !hidden.includes(node))
    .flatMap((node) =>
      nodeRows(node, depth, showAll || hidden.includes(node), options),
    )
  if (expanded) {
    if (hiddenSize > 0) rows.push({ type: 'less', key: moreKey, depth })
    return rows
  }

  const open = findNode(hidden, options.openSession?.id)
  if (open !== undefined) rows.push(openRow(open, depth))
  const count = hiddenSize - (open === undefined || open.ghost ? 0 : 1)
  if (count > 0) rows.push({ type: 'more', key: moreKey, depth, count })
  return rows
}

function nodeRows(
  node: NavNode,
  depth: number,
  showAll: boolean,
  options: NavSessionTreeOptions,
): NavRow[] {
  const hasChildren = node.children.length > 0
  const collapsed =
    hasChildren &&
    (options.parentFolds.get(node.session.id) ??
      (!node.children.some((child) => child.asking) &&
        findNode([node], options.openSession?.id) === undefined))
  const row: NavRow = {
    type: 'session',
    session: node.session,
    depth,
    hasChildren,
    collapsed,
  }
  if (!hasChildren) return [row]
  if (!collapsed) {
    const moreKey = `parent:${node.session.id}`
    return [
      row,
      ...siblingRows(node.children, depth + 1, moreKey, showAll, options),
    ]
  }
  const open = findNode(node.children, options.openSession?.id)
  return open === undefined ? [row] : [row, openRow(open, depth + 1)]
}

function countNeedsAction(node: NavNode): number {
  return node.children.reduce(
    (count, child) => count + countNeedsAction(child),
    !node.ghost && node.session.category === 'needs_action' ? 1 : 0,
  )
}

function repositoryName(repository: string) {
  return repository.slice(repository.lastIndexOf('/') + 1)
}

export function buildNavRepositories(
  options: NavSessionTreeOptions,
): NavRepository[] {
  const roots = buildRoots(
    visibleSessions(options.sessions, options.openSession),
    options.ageSeconds,
  )
  const rootsByRepository = new Map<string, NavNode[]>()
  for (const root of roots) {
    const key = root.session.repo.trim()
    const group = rootsByRepository.get(key)
    if (group === undefined) rootsByRepository.set(key, [root])
    else group.push(root)
  }

  const keys = Array.from(rootsByRepository.keys()).sort(
    (left, right) =>
      Number(left === '') - Number(right === '') ||
      repositoryName(left).localeCompare(repositoryName(right), 'en') ||
      left.localeCompare(right, 'en'),
  )
  const sharesName = (key: string) =>
    keys.some(
      (other) => other !== key && repositoryName(other) === repositoryName(key),
    )

  return keys.map((key) => {
    const group = rootsByRepository.get(key) ?? []
    const collapsed = options.collapsedRepositories.has(key)
    const open = collapsed
      ? findNode(group, options.openSession?.id)
      : undefined
    return {
      key,
      label:
        key === ''
          ? 'No repository'
          : sharesName(key)
            ? key
            : repositoryName(key),
      needsActionCount: group.reduce(
        (count, root) => count + countNeedsAction(root),
        0,
      ),
      collapsed,
      rows: collapsed
        ? open === undefined
          ? []
          : [openRow(open, 0)]
        : siblingRows(group, 0, `repo:${key}`, false, options),
    }
  })
}

// Re-render snapshot: changes whenever time alone can move a session into
// "N more".
export function countStaleSessions(
  sessions: readonly Session[],
  ageSeconds: (session: Session) => number,
) {
  return sessions.filter((session) => ageSeconds(session) >= STALE_AGE_SECONDS)
    .length
}
