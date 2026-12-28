import {
  inboxItemTitle,
  inboxItemWaitingSince,
  inboxKindLabel,
  sessionHasUnopenedTurn,
  sessionInboxItems,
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

type SessionReplyNoticeSnapshot = {
  replyIds: ReadonlySet<string>
  turnItemReplyIds: ReadonlySet<string>
  readAt: number | null
  turnUpdatedAt: string | null
}
export type ReplyNoticeSnapshot = ReadonlyMap<
  string,
  SessionReplyNoticeSnapshot
>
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

const INBOX_ITEM_REPLY_ID_PREFIX = 'inbox-item:'

export const emptyReplyToastState: ReplyToastState = {
  entries: [],
  grouped: false,
}

function timestamp(value: string | null | undefined): number | null {
  if (value == null) return null
  const parsed = Date.parse(value)
  return Number.isNaN(parsed) ? null : parsed
}

function latestReadAt(previous: number | null, current: number | null) {
  if (previous == null) return current
  if (current == null) return previous
  return Math.max(previous, current)
}

function inboxItemReplyId(key: string) {
  return `${INBOX_ITEM_REPLY_ID_PREFIX}${key}`
}

function turnReplyId(sessionId: string) {
  return `turn:${sessionId}`
}

function replyId(
  session: Session,
  reply: ReturnType<typeof sessionUnopenedReplies>[number],
) {
  return reply.type === 'turn'
    ? turnReplyId(session.id)
    : inboxItemReplyId(reply.item.key)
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
  const snapshot = new Map<string, SessionReplyNoticeSnapshot>()
  const activeReplyIds = new Map<string, Set<string>>()
  const newNotices: ReplyNotice[] = []
  const shownSession = sessions.find(({ id }) => id === shownSessionId)
  const activeSessionIds = unopenedStarredReplySessionIds(
    sessions,
    shownSession,
  )

  for (const session of sessions) {
    const replies = sessionUnopenedReplies(session)
    const previousSession = previous?.get(session.id)
    const knownItemKeys = new Set(sessionKnownInboxItemKeys(session))
    const currentItems = sessionInboxItems(session)
    const currentTurnUpdatedAt = session.updatedAt ?? null
    const replyIds = new Set(
      currentItems.map(({ key }) => inboxItemReplyId(key)),
    )
    const turnItemReplyIds = new Set(
      [...(previousSession?.turnItemReplyIds ?? [])].filter((id) => {
        if (!id.startsWith(INBOX_ITEM_REPLY_ID_PREFIX)) return false
        return knownItemKeys.has(id.slice(INBOX_ITEM_REPLY_ID_PREFIX.length))
      }),
    )
    // Keep hidden items until they disappear; an absent key can be reused for a later request.
    for (const previousId of previousSession?.replyIds ?? []) {
      if (previousId.startsWith(INBOX_ITEM_REPLY_ID_PREFIX)) {
        const key = previousId.slice(INBOX_ITEM_REPLY_ID_PREFIX.length)
        if (knownItemKeys.has(key)) replyIds.add(previousId)
      } else if (
        previousId === turnReplyId(session.id) &&
        session.category === 'later' &&
        previousSession?.turnUpdatedAt === currentTurnUpdatedAt
      ) {
        // Later can hide a new completed turn, so keep only an unchanged turn timestamp.
        replyIds.add(previousId)
      }
    }
    // Inbox items can hide an independently unread turn from sessionUnopenedReplies.
    const hasTurn = sessionHasUnopenedTurn(session)
    const currentReadAt = timestamp(session.readAt)
    const turnUpdatedAt =
      hasTurn || session.category === 'later' ? currentTurnUpdatedAt : null
    const savedReadAt = latestReadAt(
      previousSession?.readAt ?? null,
      currentReadAt,
    )
    if (hasTurn) replyIds.add(turnReplyId(session.id))
    const previousHadTurn =
      previousSession?.replyIds.has(turnReplyId(session.id)) === true
    const newTurn = hasTurn && !previousHadTurn

    const isStarredReplySession = activeSessionIds.has(session.id)
    if (!isStarredReplySession || session.isEnded === true) {
      if (newTurn) turnItemReplyIds.clear()
      snapshot.set(session.id, {
        replyIds,
        turnItemReplyIds,
        readAt: savedReadAt,
        turnUpdatedAt,
      })
      continue
    }

    const activeIds = new Set(
      replies
        .filter((reply) => reply.type === 'inbox-item')
        .map((reply) => replyId(session, reply)),
    )
    if (hasTurn) activeIds.add(turnReplyId(session.id))
    activeReplyIds.set(session.id, activeIds)

    const newItemNotices: ReplyNotice[] = []
    for (const reply of replies) {
      if (reply.type !== 'inbox-item') continue
      const id = replyId(session, reply)
      if (previousSession?.replyIds.has(id) === true) continue

      newItemNotices.push(replyNotice(session, reply))
    }

    // Only an item toasted during this work span can suppress its matching Replied notice.
    const shouldSuppressTurn =
      currentItems.length > 0 &&
      currentItems.some(
        ({ key, waiting }) =>
          turnItemReplyIds.has(inboxItemReplyId(key)) &&
          (savedReadAt === null ||
            (timestamp(waiting.requestedAt ?? waiting.since) ?? 0) >
              savedReadAt),
      )
    const newestItemNotice = newItemNotices.reduce<ReplyNotice | undefined>(
      (newest, candidate) =>
        newest === undefined || candidate.sortAt > newest.sortAt
          ? candidate
          : newest,
      undefined,
    )
    const newNotice =
      newestItemNotice ??
      (newTurn && !shouldSuppressTurn
        ? replyNotice(session, {
            type: 'turn',
            session,
          })
        : undefined)

    if (newTurn) turnItemReplyIds.clear()
    if (
      !suppressNewNotices &&
      session.activityStatus === 'working' &&
      newNotice?.replyId.startsWith(INBOX_ITEM_REPLY_ID_PREFIX) === true
    ) {
      turnItemReplyIds.add(newNotice.replyId)
    }
    snapshot.set(session.id, {
      replyIds,
      turnItemReplyIds,
      readAt: savedReadAt,
      turnUpdatedAt,
    })

    if (newNotice !== undefined) newNotices.push(newNotice)
  }

  return {
    snapshot,
    activeReplyIds,
    newNotices: suppressNewNotices
      ? []
      : newNotices.sort((left, right) => left.sortAt - right.sortAt),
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
