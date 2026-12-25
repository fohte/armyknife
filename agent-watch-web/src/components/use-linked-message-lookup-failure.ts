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
  const jumpError = useRef<{ message: string; request: string } | null>(null)
  useEffect(() => {
    jumpError.current = null
  }, [sessionId])

  // Returns the error that the refresh has to report.
  const settleLookup = useCallback(
    (lookup: LinkedMessageLookup | null, request: string) => {
      const carried = jumpError.current
      // A refresh queued behind the failed one runs before the drop is rendered,
      // so it has the same request and leaves the error for the one after it.
      if (lookup !== null || carried?.request !== request)
        jumpError.current = null
      const carriedError = carried?.message ?? null
      if (lookup === null) return carriedError
      const { messageResult, aroundFailure, aroundMessageId } = lookup
      const failure =
        messageResult.isErr() && !aroundFailure.messageNotFound
          ? messageResult.error.message
          : null
      const drop = dropJumpRef.current
      setFailedMessageId(
        failure === null || drop !== undefined ? null : aroundMessageId,
      )
      if (failure === null || drop === undefined) return carriedError
      jumpError.current = { message: failure, request }
      drop()
      return failure
    },
    [],
  )

  return { failedMessageId, settleLookup }
}
