import { useCallback, useEffect, useRef, useState } from 'react'

const pendingTimeoutMs = 35_000

export function useSessionResume(
  sessionId: string,
  isEnded: boolean,
  isResuming: boolean,
  onAction: (action: string) => Promise<boolean>,
) {
  const [requestedFor, setRequestedFor] = useState<string | null>(null)
  const resumeAttempt = useRef<{
    sessionId: string
    promise: Promise<boolean>
  } | null>(null)
  const isPending = isEnded && (isResuming || requestedFor === sessionId)

  useEffect(() => {
    if (requestedFor !== null && requestedFor !== sessionId) {
      if (resumeAttempt.current?.sessionId === requestedFor) {
        resumeAttempt.current = null
      }
      setRequestedFor(null)
      return
    }
    if (!isEnded) {
      if (resumeAttempt.current?.sessionId === sessionId) {
        resumeAttempt.current = null
      }
      setRequestedFor(null)
      return
    }
    if (requestedFor === null) return

    const timeout = window.setTimeout(() => {
      if (resumeAttempt.current?.sessionId === sessionId) {
        resumeAttempt.current = null
      }
      setRequestedFor((current) => (current === sessionId ? null : current))
    }, pendingTimeoutMs)
    return () => {
      window.clearTimeout(timeout)
    }
  }, [isEnded, requestedFor, sessionId])

  const resume = useCallback((): Promise<boolean> => {
    const currentAttempt = resumeAttempt.current
    if (currentAttempt?.sessionId === sessionId) return currentAttempt.promise
    if (isPending) return Promise.resolve(false)
    const requestedSessionId = sessionId
    setRequestedFor(requestedSessionId)
    const promise = Promise.resolve()
      .then(() => onAction('resume'))
      .then(
        (success) => {
          if (!success) {
            if (resumeAttempt.current?.promise === promise) {
              resumeAttempt.current = null
            }
            setRequestedFor((current) =>
              current === requestedSessionId ? null : current,
            )
          }
          return success
        },
        () => {
          if (resumeAttempt.current?.promise === promise) {
            resumeAttempt.current = null
          }
          setRequestedFor((current) =>
            current === requestedSessionId ? null : current,
          )
          return false
        },
      )
    resumeAttempt.current = { sessionId, promise }
    return promise
  }, [isPending, onAction, sessionId])

  return { isPending, resume }
}
