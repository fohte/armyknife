import { useEffect, useMemo, useRef, useState } from 'react'

import { isPathQuery, searchDirectories } from '#directory-search'
import { getSessionDirectories, type SessionDirectory } from '#new-session-api'

type Loaded = { directories: SessionDirectory[]; error: string | null }

const NOTHING: SessionDirectory[] = []

export function useDirectorySearch(active: boolean, query: string) {
  const [candidates, setCandidates] = useState<Loaded | null>(null)
  const [pathCheck, setPathCheck] = useState<
    (Loaded & { query: string }) | null
  >(null)
  const [attempt, setAttempt] = useState(0)
  const failedRef = useRef(false)

  useEffect(() => {
    if (!active) return
    let cancelled = false
    failedRef.current = false
    void getSessionDirectories().match(
      (directories) => {
        if (!cancelled) setCandidates({ directories, error: null })
      },
      (error) => {
        if (cancelled) return
        failedRef.current = true
        setCandidates({ directories: [], error: error.message })
      },
    )
    return () => {
      cancelled = true
      setCandidates(null)
    }
  }, [active, attempt])

  // Typing again retries a list that failed to load.
  useEffect(() => {
    if (failedRef.current) setAttempt((previous) => previous + 1)
  }, [query])

  useEffect(() => {
    if (!active || !isPathQuery(query)) return
    let cancelled = false
    const timeout = window.setTimeout(() => {
      void getSessionDirectories(query).match(
        (directories) => {
          if (!cancelled) setPathCheck({ query, directories, error: null })
        },
        (error) => {
          if (!cancelled)
            setPathCheck({ query, directories: [], error: error.message })
        },
      )
    }, 150)
    return () => {
      cancelled = true
      window.clearTimeout(timeout)
      setPathCheck(null)
    }
  }, [active, query])

  // Compared while rendering, so that no frame pairs a query with the answer
  // for another one.
  const checked =
    isPathQuery(query) && pathCheck?.query === query ? pathCheck : null
  const isLoading =
    active && (candidates === null || (isPathQuery(query) && checked === null))
  const error = candidates?.error ?? checked?.error ?? null
  const found = useMemo(
    () =>
      searchDirectories(
        candidates?.directories ?? NOTHING,
        checked?.directories ?? NOTHING,
        query,
      ),
    [candidates, checked, query],
  )

  return {
    // Empty while the list is hidden, so that Enter cannot pick an unseen row.
    directories: isLoading || error !== null ? NOTHING : found,
    isLoading,
    error,
  }
}
