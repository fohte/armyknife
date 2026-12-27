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
  const readState = useRef({
    sessionId: undefined as string | undefined,
    attemptedReplies: new Set<string>(),
    readAtWasSet: false,
  })

  useEffect(
    () =>
      subscribeToPageVisibility(
        typeof document === 'undefined' ? undefined : document,
        setPageVisible,
      ),
    [],
  )

  useEffect(() => {
    if (!pageVisible || session === undefined) {
      readState.current = {
        sessionId: undefined,
        attemptedReplies: new Set(),
        readAtWasSet: false,
      }
      return
    }

    if (readState.current.sessionId !== session.id) {
      readState.current = {
        sessionId: session.id,
        attemptedReplies: new Set(),
        readAtWasSet: false,
      }
    }

    const hasReadAt = session.readAt != null
    if (readState.current.readAtWasSet && !hasReadAt) {
      readState.current.attemptedReplies = new Set()
    }
    readState.current.readAtWasSet = hasReadAt

    const replies = sessionUnopenedReplies(session)
    if (replies.length === 0 && !session.unread) return
    const attempted = readState.current.attemptedReplies
    const replyKeys = replies.map(replyKey)
    if (replyKeys.length === 0 && session.unread) {
      replyKeys.push(`turn:${session.updatedAt ?? ''}`)
    }
    const newReplyKeys = replyKeys.filter((key) => !attempted.has(key))
    if (newReplyKeys.length === 0) return
    for (const key of newReplyKeys) attempted.add(key)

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
