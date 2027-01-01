import { useCallback, useEffect, useRef, useState } from 'react'

import { getVibeAccess, type SessionDirectory } from '#new-session-api'

export type NewSessionVibeAccess = 'checking' | 'allowed' | 'denied' | 'failed'

export type NewSessionVibeNote = 'on' | 'denied' | 'turned-off' | 'failed'

type CheckResult = {
  directory: SessionDirectory
  access: Exclude<NewSessionVibeAccess, 'checking'>
}

export function useNewSessionVibe(
  active: boolean,
  directory: SessionDirectory | null,
  initialRequested: boolean,
) {
  // What the user chose, which is not shown as on until the access is known.
  const [requested, setRequested] = useState(initialRequested)
  const requestedRef = useRef(requested)
  requestedRef.current = requested
  const [result, setResult] = useState<CheckResult | null>(null)
  const [note, setNote] = useState<NewSessionVibeNote | null>(null)
  const sequence = useRef(0)

  const check = useCallback((target: SessionDirectory) => {
    sequence.current += 1
    const request = sequence.current
    setResult(null)
    setNote(null)
    void getVibeAccess(target.path).match(
      (allowed) => {
        if (sequence.current !== request) return
        setResult({ directory: target, access: allowed ? 'allowed' : 'denied' })
        if (allowed || !requestedRef.current) return
        setRequested(false)
        setNote('turned-off')
      },
      (error) => {
        if (sequence.current !== request) return
        console.warn('Failed to check vibe access', error)
        setResult({ directory: target, access: 'failed' })
      },
    )
  }, [])

  useEffect(() => {
    if (!active || directory === null) return
    check(directory)
    return () => {
      sequence.current += 1
      setResult(null)
      setNote(null)
    }
  }, [active, check, directory])

  // A result for another directory must not show.
  const access: NewSessionVibeAccess =
    result !== null && result.directory === directory
      ? result.access
      : 'checking'

  const press = useCallback(() => {
    if (access === 'checking') return
    if (access !== 'allowed') {
      setNote(access)
      return
    }
    setRequested(!requestedRef.current)
    setNote(requestedRef.current ? null : 'on')
  }, [access])

  const dismissNote = useCallback(() => {
    setNote(null)
  }, [])

  const retry = useCallback(() => {
    if (directory !== null) check(directory)
  }, [check, directory])

  const reset = useCallback(() => {
    requestedRef.current = false
    setRequested(false)
    setNote(null)
  }, [])

  return {
    requested,
    reset,
    vibe: {
      on: requested && access === 'allowed',
      access,
      note,
      press,
      dismissNote,
      retry,
    },
  }
}
