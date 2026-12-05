import type { SessionNavigationRow } from '#session-navigation'
import type { Session, UntilDoneTarget } from '#types'

export type LaterGroupData = {
  id: string
  target: UntilDoneTarget
  sessions: Session[]
}

export function laterGroupId(target: UntilDoneTarget) {
  return target.id
}

function waitingTargetsForSession(session: Session) {
  const wait = session.untilDone
  if (wait?.waiting !== true) return []

  const seenTargetIds = new Set<string>()
  const targets: UntilDoneTarget[] = []
  for (const target of wait.targets) {
    if (target.state !== 'waiting' || seenTargetIds.has(target.id)) continue
    seenTargetIds.add(target.id)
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
