import {
  inboxItemTitle,
  inboxItemWaitingSince,
  inboxKindLabel,
  sessionKnownInboxItemKeys,
  sessionUnopenedReplies,
  unopenedStarredReplySessionIds,
} from '#inbox-items'
import type { Session } from '#types'

export type ReplyNotice = {
  replyId: string
  sessionId: string
  sessionTitle: string
  kind: string
  iconKind: string
  detail: string | null
  documentId?: string
  sortAt: number
}

export type ReplyNoticeSnapshot = ReadonlyMap<string, ReadonlySet<string>>
export type ActiveReplyNoticeIds = ReadonlyMap<string, ReadonlySet<string>>

export type ReplyNoticeObservation = {
  snapshot: ReplyNoticeSnapshot
  activeReplyIds: ActiveReplyNoticeIds
  newNotices: ReplyNotice[]
}

export type ReplyToastEntry = {
  notice: ReplyNotice
}

export type ReplyToastState = {
  entries: ReplyToastEntry[]
  grouped: boolean
}

export const REPLY_TOAST_AUTO_DISMISS_MS = 8_000

export const emptyReplyToastState: ReplyToastState = {
  entries: [],
  grouped: false,
}

function replyId(
  session: Session,
  reply: ReturnType<typeof sessionUnopenedReplies>[number],
) {
  return reply.type === 'turn'
    ? `turn:${session.id}`
    : `inbox-item:${reply.item.key}`
}

function replyNotice(
  session: Session,
  reply: ReturnType<typeof sessionUnopenedReplies>[number],
): ReplyNotice {
  if (reply.type === 'turn') {
    const updatedAt = Date.parse(session.updatedAt ?? '')
    return {
      replyId: replyId(session, reply),
      sessionId: session.id,
      sessionTitle: session.title,
      kind: 'Replied',
      iconKind: 'Replied',
      detail: session.lastReplyLine ?? null,
      sortAt: Number.isNaN(updatedAt) ? 0 : updatedAt,
    }
  }

  return {
    replyId: replyId(session, reply),
    sessionId: session.id,
    sessionTitle: session.title,
    kind: inboxKindLabel(reply.item.waiting.kind),
    iconKind: reply.item.waiting.kind,
    detail: inboxItemTitle(reply.item),
    ...(reply.item.waiting.kind === 'Review' &&
    reply.item.waiting.document !== undefined
      ? { documentId: reply.item.waiting.document.id }
      : {}),
    sortAt: inboxItemWaitingSince(reply.item),
  }
}

export function observeReplyNotices(
  previous: ReplyNoticeSnapshot | null,
  sessions: readonly Session[],
  shownSessionId: string | null,
  suppressNewNotices = false,
): ReplyNoticeObservation {
  const snapshot = new Map<string, Set<string>>()
  const activeReplyIds = new Map<string, Set<string>>()
  const newestNewNoticeBySession = new Map<string, ReplyNotice>()
  const shownSession = sessions.find(({ id }) => id === shownSessionId)
  const activeSessionIds = unopenedStarredReplySessionIds(
    sessions,
    shownSession,
  )

  for (const session of sessions) {
    const replies = sessionUnopenedReplies(session)
    const replyIds = new Set([
      ...sessionKnownInboxItemKeys(session).map((key) => `inbox-item:${key}`),
      ...replies.map((reply) => replyId(session, reply)),
    ])
    for (const previousId of previous?.get(session.id) ?? []) {
      if (previousId.startsWith('inbox-item:')) replyIds.add(previousId)
    }
    snapshot.set(session.id, replyIds)

    if (!activeSessionIds.has(session.id) || session.isEnded === true) continue

    activeReplyIds.set(
      session.id,
      new Set(replies.map((reply) => replyId(session, reply))),
    )
    const previousReplyIds = previous?.get(session.id)
    for (const reply of replies) {
      const id = replyId(session, reply)
      if (previousReplyIds?.has(id) === true) continue

      const candidate = replyNotice(session, reply)
      const newest = newestNewNoticeBySession.get(session.id)
      if (newest === undefined || candidate.sortAt > newest.sortAt) {
        newestNewNoticeBySession.set(session.id, candidate)
      }
    }
  }

  return {
    snapshot,
    activeReplyIds,
    newNotices: suppressNewNotices
      ? []
      : [...newestNewNoticeBySession.values()].sort(
          (left, right) => left.sortAt - right.sortAt,
        ),
  }
}

export function upsertReplyToast(
  state: ReplyToastState,
  notice: ReplyNotice,
): ReplyToastState {
  const entries = [
    { notice },
    ...state.entries.filter(
      ({ notice: current }) => current.sessionId !== notice.sessionId,
    ),
  ]

  return { entries, grouped: state.grouped || entries.length >= 3 }
}

export function reconcileReplyToasts(
  state: ReplyToastState,
  activeReplyIds: ActiveReplyNoticeIds,
): ReplyToastState {
  const entries = state.entries.filter(
    ({ notice }) =>
      activeReplyIds.get(notice.sessionId)?.has(notice.replyId) === true,
  )
  if (entries.length === state.entries.length) return state
  return entries.length === 0
    ? emptyReplyToastState
    : { entries, grouped: state.grouped }
}

export function dismissReplyToast(
  state: ReplyToastState,
  sessionId: string,
): ReplyToastState {
  const entries = state.entries.filter(
    ({ notice }) => notice.sessionId !== sessionId,
  )
  return entries.length === 0
    ? emptyReplyToastState
    : { entries, grouped: state.grouped }
}

export function dismissAllReplyToasts(state: ReplyToastState): ReplyToastState {
  return state.entries.length === 0 ? state : emptyReplyToastState
}
