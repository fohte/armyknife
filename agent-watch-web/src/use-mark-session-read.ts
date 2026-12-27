import { useEffect, useRef, useState } from 'react'

import { sessionUnopenedReplies } from '#inbox-items'
import { isOkResponse } from '#queued-prompt-http'
import { requestPostJson } from '#session-operation-http'
import { isPageVisible, subscribeToPageVisibility } from '#session-visibility'
import type { Session } from '#types'

function replyKey(reply: ReturnType<typeof sessionUnopenedReplies>[number]) {
  if (reply.type === 'turn') return `turn:${reply.session.updatedAt ?? ''}`

  return `item:${reply.item.key}:${reply.item.waiting.since}:${reply.item.session.updatedAt ?? ''}`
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
    const newReplyKeys = replies
      .map(replyKey)
      .filter((key) => !attempted.has(key))
    if (newReplyKeys.length === 0) return
    for (const key of newReplyKeys) attempted.add(key)
    attemptedReplies.current.set(session.id, attempted)

    void requestPostJson(
      `/api/sessions/${encodeURIComponent(session.id)}/read`,
      isOkResponse,
    ).match(
      () => undefined,
      (error) => {
        console.warn('Failed to mark session read', error)
        for (const key of newReplyKeys) attempted.delete(key)
      },
    )
  }, [pageVisible, session])
}
