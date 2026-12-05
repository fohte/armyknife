import type { Session, UntilDoneTarget } from '#types'

export type LaterGroupData = {
  id: string
  target: UntilDoneTarget
  sessions: Session[]
}

export function laterGroupId(target: UntilDoneTarget) {
  return target.id
}

export function separateLaterSessions(sessions: readonly Session[]) {
  const groups = new Map<string, LaterGroupData>()
  const regularLater: Session[] = []

  for (const session of sessions) {
    const wait = session.untilDone
    const waitingTargets =
      wait?.waiting === true
        ? wait.targets.filter((target) => target.state === 'waiting')
        : []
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

export function laterSessionGroupIds(session: Session) {
  const wait = session.untilDone
  return wait?.waiting === true && wait.targets.length > 0
    ? wait.targets
        .filter((target) => target.state === 'waiting')
        .map(laterGroupId)
    : []
}
