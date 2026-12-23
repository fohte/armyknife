import type { Session } from '#types'

export type NavRow = {
  session: Session
  depth: number
  hasChildren: boolean
  collapsed: boolean
}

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
}

type NavNode = {
  session: Session
  // Ended, listed only while its conversation is open.
  ghost: boolean
  children: NavNode[]
  // The best category rank and the lowest age in the subtree, itself included.
  rank: number
  age: number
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
    session: node.session,
    depth,
    hasChildren: false,
    collapsed: false,
  }
}

function nodeRows(
  node: NavNode,
  depth: number,
  options: NavSessionTreeOptions,
): NavRow[] {
  const hasChildren = node.children.length > 0
  const collapsed =
    hasChildren &&
    (options.parentFolds.get(node.session.id) ??
      (node.children.every(
        (child) => child.rank !== CATEGORY_RANK.needs_action,
      ) &&
        findNode([node], options.openSession?.id) === undefined))
  const row: NavRow = {
    session: node.session,
    depth,
    hasChildren,
    collapsed,
  }
  if (!hasChildren) return [row]
  if (!collapsed) {
    return [
      row,
      ...node.children.flatMap((child) => nodeRows(child, depth + 1, options)),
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
        : group.flatMap((root) => nodeRows(root, 0, options)),
    }
  })
}
