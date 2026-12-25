import { useCallback, useEffect, useRef, useState } from 'react'

import type { LinkedMessageWindowRefresh } from '#components/use-linked-message-window'

type LinkedMessageLookup = Extract<
  LinkedMessageWindowRefresh,
  { kind: 'lookup' }
>

// What a failed lookup of a linked message leaves behind. A link stays failed
// until it is reopened, while a keyboard jump, which has nothing to reopen, is
// dropped and only reports the error.
export function useLinkedMessageLookupFailure(
  sessionId: string,
  dropJump: (() => void) | undefined,
) {
  const [failedMessageId, setFailedMessageId] = useState<string | null>(null)
  const dropJumpRef = useRef(dropJump)
  dropJumpRef.current = dropJump
  // Dropping the jump refreshes again, which has to keep reporting the error.
  const jumpError = useRef<string | null>(null)
  useEffect(() => {
    jumpError.current = null
  }, [sessionId])

  // Returns the error that the refresh has to report.
  const settleLookup = useCallback((lookup: LinkedMessageLookup | null) => {
    const carried = jumpError.current
    jumpError.current = null
    if (lookup === null) return carried
    const { messageResult, aroundFailure, aroundMessageId } = lookup
    const failure =
      messageResult.isErr() && !aroundFailure.messageNotFound
        ? messageResult.error.message
        : null
    const drop = dropJumpRef.current
    setFailedMessageId(
      failure === null || drop !== undefined ? null : aroundMessageId,
    )
    if (failure === null || drop === undefined) return carried
    jumpError.current = failure
    drop()
    return failure
  }, [])

  return { failedMessageId, settleLookup }
}
