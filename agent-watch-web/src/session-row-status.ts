import type { Session } from '#types'

export type SessionRowStatusData = Pick<Session, 'category' | 'kind'>

export function sessionRowStatusClassName(session: SessionRowStatusData) {
  const usesKindIcon =
    session.category !== 'in_progress' &&
    session.category !== 'waiting' &&
    session.category !== 'done'
  const errorClass =
    usesKindIcon && session.kind === 'Error' ? ' session-row-status--error' : ''

  return `session-row-status category-${session.category}${errorClass}`
}

export function sessionRowStatusLabel(session: SessionRowStatusData) {
  if (session.category === 'in_progress') return 'Working'
  if (session.category === 'waiting') return 'Waiting'
  if (session.category === 'done') return 'Done'
  if (session.kind === 'Todo') return 'To-do'
  return session.kind ?? 'Stopped'
}

export function sessionActionStatusLabel(session: SessionRowStatusData) {
  return session.category === 'later' ? 'Later' : sessionRowStatusLabel(session)
}
