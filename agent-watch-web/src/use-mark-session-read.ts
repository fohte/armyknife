import { useEffect, useRef, useState } from 'react'

import { sessionUnopenedReplies } from '#inbox-items'
import { requestPostJson } from '#session-operation-http'
import { isPageVisible, subscribeToPageVisibility } from '#session-visibility'
import type { Session } from '#types'

function isSuccess(value: unknown): value is { ok: true } {
  return (
    typeof value === 'object' &&
    value !== null &&
    'ok' in value &&
    value.ok === true
  )
}

function replyKey(reply: ReturnType<typeof sessionUnopenedReplies>[number]) {
  return reply.type === 'inbox-item'
    ? `item:${reply.item.key}:${reply.item.waiting.since}`
    : `turn:${reply.session.updatedAt ?? ''}`
}

export function useMarkSessionRead(session: Session | undefined) {
  const [pageVisible, setPageVisible] = useState(() =>
    typeof document === 'undefined' ? true : isPageVisible(document),
  )
  const attemptedReplies = useRef(new Map<string, Set<string>>())

  useEffect(
    () =>
      subscribeToPageVisibility(
        typeof document === 'undefined' ? undefined : document,
        setPageVisible,
      ),
    [],
  )

  useEffect(() => {
    if (!pageVisible || session === undefined) return

    const replies = sessionUnopenedReplies(session)
    if (replies.length === 0) return
    const attempted = attemptedReplies.current.get(session.id) ?? new Set()
    const hasNewReply = replies.some((reply) => !attempted.has(replyKey(reply)))
    for (const reply of replies) attempted.add(replyKey(reply))
    attemptedReplies.current.set(session.id, attempted)
    if (!hasNewReply) return

    void requestPostJson(
      `/api/sessions/${encodeURIComponent(session.id)}/read`,
      isSuccess,
    ).match(
      () => undefined,
      () => undefined,
    )
  }, [pageVisible, session])
}
