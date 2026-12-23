import type { SessionNavigationRow } from '#session-navigation'
import type { Session, UntilDoneTarget } from '#types'

export type LaterGroupData = {
  id: string
  target: UntilDoneTarget
  sessions: Session[]
}

// Waiting for the approval of a pull request is a group apart from waiting for
// its merge.
function laterGroupId(target: UntilDoneTarget) {
  return target.condition === 'approved' ? `${target.id}#approved` : target.id
}

function waitingTargetsForSession(session: Session) {
  const wait = session.untilDone
  if (wait?.waiting !== true) return []

  const seenGroupIds = new Set<string>()
  const targets: UntilDoneTarget[] = []
  for (const target of wait.targets) {
    const groupId = laterGroupId(target)
    if (target.state !== 'waiting' || seenGroupIds.has(groupId)) continue
    seenGroupIds.add(groupId)
    targets.push(target)
  }
  return targets
}

export function separateLaterSessions(sessions: readonly Session[]) {
  const groups = new Map<string, LaterGroupData>()
  const regularLater: Session[] = []

  for (const session of sessions) {
    const waitingTargets = waitingTargetsForSession(session)
    if (waitingTargets.length === 0) {
      regularLater.push(session)
      continue
    }

    for (const target of waitingTargets) {
      const id = laterGroupId(target)
      const group = groups.get(id) ?? {
        id,
        target,
        sessions: [],
      }
      group.sessions.push(session)
      groups.set(id, group)
    }
  }

  return { groups: Array.from(groups.values()), regularLater }
}

export function orderLaterSessionsForDisplay(sessions: readonly Session[]) {
  const { groups, regularLater } = separateLaterSessions(sessions)
  const seenSessionIds = new Set<string>()
  const groupedSessions = groups.flatMap((group) =>
    group.sessions.filter((session) => {
      if (seenSessionIds.has(session.id)) return false
      seenSessionIds.add(session.id)
      return true
    }),
  )
  return [...groupedSessions, ...regularLater]
}

export function laterSessionRowsForDisplay(
  sessions: readonly Session[],
): SessionNavigationRow[] {
  const { groups, regularLater } = separateLaterSessions(sessions)
  return [
    ...groups.flatMap((group) =>
      group.sessions.map((session) => ({ session, groupId: group.id })),
    ),
    ...regularLater.map((session) => ({ session, groupId: null })),
  ]
}

export function laterSessionGroupIds(session: Session) {
  return waitingTargetsForSession(session).map(laterGroupId)
}
