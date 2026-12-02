import type { Session, UntilDoneTarget } from '#types'

export type LaterGroupData = {
  id: string
  targets: readonly UntilDoneTarget[]
  sessions: Session[]
}

export function laterGroupId(targets: readonly UntilDoneTarget[]) {
  return JSON.stringify(
    targets.map((target) => `${target.kind}:${target.id}`).sort(),
  )
}

export function separateLaterSessions(sessions: readonly Session[]) {
  const groups = new Map<string, LaterGroupData>()
  const regularLater: Session[] = []

  for (const session of sessions) {
    const wait = session.untilDone
    if (wait?.waiting !== true || wait.targets.length === 0) {
      regularLater.push(session)
      continue
    }

    const id = laterGroupId(wait.targets)
    const group = groups.get(id) ?? {
      id,
      targets: wait.targets,
      sessions: [],
    }
    group.sessions.push(session)
    groups.set(id, group)
  }

  return { groups: Array.from(groups.values()), regularLater }
}

export function orderLaterSessionsForDisplay(sessions: readonly Session[]) {
  const { groups, regularLater } = separateLaterSessions(sessions)
  return [...groups.flatMap((group) => group.sessions), ...regularLater]
}

export function laterSessionGroupId(session: Session) {
  const wait = session.untilDone
  return wait?.waiting === true && wait.targets.length > 0
    ? laterGroupId(wait.targets)
    : null
}
