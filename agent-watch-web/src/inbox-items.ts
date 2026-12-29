import {
  kindLabel,
  shortTargetLabel,
} from '#components/review-document-summary'
import type { InboxSort } from '#inbox-sort'
import type { PullRequest, Session, WaitingItem } from '#types'

// One thing a session waits for the user on, which the Inbox shows as one row.
export type InboxItem = {
  // Unique among the items of all sessions.
  key: string
  session: Session
  // A PR to merge has the kind `Merge`, which the server never sends.
  waiting: WaitingItem
  // Set on a `Merge` item, as it was when the item was listed.
  pullRequest?: PullRequest
}

export type InboxItemGroup = {
  name: 'Starred' | 'Others'
  items: InboxItem[]
}

type UnopenedReply =
  { type: 'inbox-item'; item: InboxItem } | { type: 'turn'; session: Session }

// Keeps an item the same object while its session does, for memoized rows.
const itemsBySession = new WeakMap<Session, InboxItem[]>()
const knownItemKeysBySession = new WeakMap<Session, string[]>()

export function sessionInboxItems(session: Session): InboxItem[] {
  const cached = itemsBySession.get(session)
  if (cached !== undefined) return cached
  const items = buildInboxItems(session)
  itemsBySession.set(session, items)
  return items
}

export function sessionUnopenedReplies(session: Session): UnopenedReply[] {
  const items = sessionInboxItems(session)
  const readAt = timestamp(session.readAt ?? undefined)
  if (items.length > 0) {
    return items.flatMap((item) =>
      session.readAt == null ||
      timestamp(item.waiting.requestedAt ?? item.waiting.since) > readAt
        ? [{ type: 'inbox-item' as const, item }]
        : [],
    )
  }
  if (sessionHasUnopenedTurn(session)) {
    return [{ type: 'turn', session }]
  }
  return []
}

export function sessionHasUnopenedTurn(session: Session) {
  return (
    (session.unread || (session.isPaused && session.readAt == null)) &&
    (session.category === 'needs_action' || session.category === 'done')
  )
}

function isStarredSessionNotShown(
  session: Session,
  shownSession: Session | undefined,
) {
  return session.isToday === true && session.id !== shownSession?.id
}

export function sessionKnownInboxItemKeys(session: Session): string[] {
  const cached = knownItemKeysBySession.get(session)
  if (cached !== undefined) return cached

  if (session.isEnded === true) {
    const keys: string[] = []
    knownItemKeysBySession.set(session, keys)
    return keys
  }

  const items = [
    ...sessionInboxItems(session),
    ...keyedItems(session, session.waitingItems ?? []),
    ...keyedItems(session, session.unlistedWaitingItems ?? []),
    ...mergeInboxItems({ ...session, category: 'waiting' }),
  ]
  const keys = [...new Set(items.map(({ key }) => key))]
  knownItemKeysBySession.set(session, keys)
  return keys
}

export function unopenedStarredReplySessionIds(
  sessions: readonly Session[],
  shownSession: Session | undefined,
): ReadonlySet<string> {
  return new Set(
    sessions
      .filter(
        (session) =>
          isStarredSessionNotShown(session, shownSession) &&
          sessionUnopenedReplies(session).length > 0,
      )
      .map((session) => session.id),
  )
}

function buildInboxItems(session: Session): InboxItem[] {
  if (session.isEnded === true) return []
  return [...waitingInboxItems(session), ...mergeInboxItems(session)]
}

function waitingInboxItems(session: Session): InboxItem[] {
  return session.category === 'needs_action'
    ? keyedItems(session, session.waitingItems ?? [])
    : []
}

// Whether the session still waits for the item, listed or not. Not for `Merge`
// items, which always yield false.
export function stillWaitsFor(session: Session, key: string) {
  return keyedItems(session, [
    // First, so that an item keeps the key it was listed with.
    ...(session.waitingItems ?? []),
    ...(session.unlistedWaitingItems ?? []),
  ]).some((item) => item.key === key)
}

function keyedItems(
  session: Session,
  waitingItems: readonly WaitingItem[],
): InboxItem[] {
  const seen = new Map<string, number>()
  return (
    waitingItems
      // A stopped session has nothing to answer.
      .filter((waiting) => waiting.kind !== 'Stopped')
      .map((waiting) => {
        const id = JSON.stringify([
          session.id,
          waiting.kind,
          waiting.seq ?? waiting.requestId ?? waiting.document?.id ?? null,
        ])
        // Permission waits of subagents can share every identifying value.
        const occurrence = seen.get(id) ?? 0
        seen.set(id, occurrence + 1)
        return { key: `${id}:${String(occurrence)}`, session, waiting }
      })
  )
}

function offersMerge({ category, untilDone }: Session) {
  switch (category) {
    case 'needs_action':
    case 'waiting':
    case 'done':
      return true
    // A wait until done, as opposed to the user putting the session off.
    case 'later':
      return untilDone?.waiting === true
    default:
      return false
  }
}

function mergeInboxItems(session: Session): InboxItem[] {
  if (!offersMerge(session)) return []
  return (session.pullRequests ?? []).flatMap((pullRequest) => {
    const { owner, repo, number, readyToMergeSince } = pullRequest
    if (readyToMergeSince === undefined) return []
    return [
      {
        key: JSON.stringify([session.id, 'Merge', owner, repo, number]),
        session,
        pullRequest,
        waiting: {
          kind: 'Merge',
          since: readyToMergeSince,
          title: pullRequestTitle(pullRequest),
        },
      },
    ]
  })
}

export function listInboxItems(sessions: readonly Session[]): InboxItem[] {
  return sessions.flatMap(sessionInboxItems)
}

export function inboxKindLabel(kind: string) {
  return kind === 'Todo' ? 'To-do' : kind
}

function pullRequestTitle({ number, title }: Partial<PullRequest>) {
  const reference = `PR #${String(number)}`
  return title === undefined || title === ''
    ? reference
    : `${reference} ${title}`
}

function reviewTitle(session: Session, waiting: WaitingItem) {
  const { document } = waiting
  if (document === undefined) {
    return session.pullRequest === null
      ? 'crit のレビュー'
      : pullRequestTitle(session.pullRequest)
  }
  const { repository, pullRequestNumber, title } = document.target
  if (document.kind === 'review_replies' && pullRequestNumber !== undefined) {
    const pullRequest = [
      ...(session.pullRequests ?? []),
      ...(session.pullRequest === null ? [] : [session.pullRequest]),
    ].find(
      (candidate) =>
        candidate.number === pullRequestNumber &&
        (repository === undefined ||
          candidate.owner === undefined ||
          candidate.repo === undefined ||
          `${candidate.owner}/${candidate.repo}` === repository),
    )
    if (pullRequest !== undefined) return pullRequestTitle(pullRequest)
  }
  if (title !== undefined && title !== '') return title
  const kind = kindLabel(document)
  const target = shortTargetLabel(document)
  return target === '' || target === kind ? kind : `${kind} ${target}`
}

export function inboxItemTitle({ session, waiting }: InboxItem) {
  if (waiting.title !== undefined) return waiting.title
  if (waiting.kind === 'Approve') {
    return waiting.tool === undefined
      ? 'ツールの実行'
      : `${waiting.tool} の実行`
  }
  if (waiting.kind === 'Review') return reviewTitle(session, waiting)
  const preview = session.preview?.split(/\r?\n/u)[0]?.trim()
  return preview === undefined || preview === '' ? session.title : preview
}

function timestamp(value: string | undefined) {
  const parsed = Date.parse(value ?? '')
  return Number.isNaN(parsed) ? 0 : parsed
}

// The wait whose end brought the item back. A PR to merge does not come from one.
export function inboxItemWaitResult({ session, waiting }: InboxItem) {
  return waiting.kind === 'Merge' ? undefined : session.untilDoneResult
}

// A wait that ended brings the item back, so its age starts again from there.
export function inboxItemWaitingSince(item: InboxItem) {
  return Math.max(
    timestamp(item.waiting.since),
    timestamp(inboxItemWaitResult(item)?.occurredAt),
  )
}

// A session without a task comes last.
function priorityRank({ session }: InboxItem) {
  if (session.task === null) return Number.MAX_SAFE_INTEGER
  return session.task.priorityOrder ?? Number.MAX_SAFE_INTEGER - 1
}

export function groupInboxItems(
  items: readonly InboxItem[],
  sort: InboxSort,
): InboxItemGroup[] {
  const newestFirst = (left: InboxItem, right: InboxItem) =>
    inboxItemWaitingSince(right) - inboxItemWaitingSince(left)
  const byPriority = (left: InboxItem, right: InboxItem) =>
    priorityRank(left) - priorityRank(right) || newestFirst(left, right)
  const compare = {
    updated: newestFirst,
    priority: byPriority,
    project: (left: InboxItem, right: InboxItem) =>
      left.session.project.localeCompare(right.session.project) ||
      byPriority(left, right),
  }[sort]
  const sorted = [...items].sort(compare)

  return (['Starred', 'Others'] as const).flatMap((name) => {
    const grouped = sorted.filter(
      ({ session }) => (session.isToday === true) === (name === 'Starred'),
    )
    return grouped.length === 0 ? [] : [{ name, items: grouped }]
  })
}
