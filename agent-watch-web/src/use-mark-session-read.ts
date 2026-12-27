import { useEffect, useRef, useState } from 'react'

import { sessionUnopenedReplies } from '#inbox-items'
import { isOkResponse } from '#queued-prompt-http'
import { requestPostJson } from '#session-operation-http'
import { isPageVisible, subscribeToPageVisibility } from '#session-visibility'
import type { Session } from '#types'

function replyKey(reply: ReturnType<typeof sessionUnopenedReplies>[number]) {
  if (reply.type === 'turn') return `turn:${reply.session.updatedAt ?? ''}`

  return `item:${reply.item.key}:${reply.item.waiting.since}`
}

export function useMarkSessionRead(session: Session | undefined) {
  const [pageVisible, setPageVisible] = useState(() =>
    typeof document === 'undefined' ? true : isPageVisible(document),
  )
  const attemptedReplies = useRef(new Map<string, Set<string>>())
  const readAtWasSet = useRef(new Map<string, boolean>())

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

    const hasReadAt = session.readAt != null
    if (readAtWasSet.current.get(session.id) === true && !hasReadAt) {
      attemptedReplies.current.delete(session.id)
    }
    readAtWasSet.current.set(session.id, hasReadAt)

    const replies = sessionUnopenedReplies(session)
    if (replies.length === 0 && !session.unread) return
    const attempted = attemptedReplies.current.get(session.id) ?? new Set()
    const replyKeys = replies.map(replyKey)
    if (replyKeys.length === 0 && session.unread) {
      replyKeys.push(`turn:${session.updatedAt ?? ''}`)
    }
    const newReplyKeys = replyKeys.filter((key) => !attempted.has(key))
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
