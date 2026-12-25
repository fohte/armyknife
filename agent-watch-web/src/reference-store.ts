import type { ResultAsync } from 'neverthrow'
import { useSyncExternalStore } from 'react'

// What is known about one thing that conversations refer to.
export type ReferenceEntry<T> =
  | { status: 'loading' }
  | { status: 'found'; value: T }
  | { status: 'missing' }
  | { status: 'failed' }

// Stands in an answer for a key that could not be looked up.
export const lookupFailed = Symbol('lookupFailed')

type ReferenceAnswer<T> = ResultAsync<ReadonlyMap<string, T>, unknown>

export type ReferenceStore<T> = ReturnType<typeof createReferenceStore<T>>

// Each kind of reference has a store of its own, so that a slow kind delays no
// other.
export function createReferenceStore<T>({
  lookUp,
  complete,
  carryOver,
  keyOf = (reference) => reference,
  staleAfterMs = Number.POSITIVE_INFINITY,
}: {
  // Looks the keys up in one request. A key the answer lacks has no record.
  lookUp: (keys: string[]) => ReferenceAnswer<T | typeof lookupFailed>
  // Answers again for the found keys, with what `lookUp` did not wait for.
  complete?: (keys: string[]) => ReferenceAnswer<T>
  // Adds to a new `lookUp` answer what it lacks of the shown one, to keep that
  // until `complete` answers.
  carryOver?: (shown: T, next: T) => T
  // Gives references written differently the same key.
  keyOf?: (reference: string) => string
  // An answer this old is looked up again when asked for, and stays shown until
  // the new one arrives.
  staleAfterMs?: number
}) {
  const entries = new Map<string, ReferenceEntry<T>>()
  const listeners = new Set<() => void>()
  const answeredAt = new Map<string, number>()
  const refreshing = new Set<string>()
  let linkableKeys: ReadonlySet<string> = new Set()
  let foundValues: ReadonlyMap<string, T> = new Map()
  let batch: string[] = []
  let batchNumber = 0
  // The batch that each key waits for, so that an older answer cannot replace a
  // newer one.
  const awaited = new Map<string, number>()

  const publish = () => {
    const next = Array.from(entries).flatMap(([key, { status }]) =>
      status === 'missing' ? [] : [key],
    )
    if (
      next.length !== linkableKeys.size ||
      next.some((key) => !linkableKeys.has(key))
    ) {
      linkableKeys = new Set(next)
    }
    const found = Array.from(entries).flatMap(([key, entry]) =>
      entry.status === 'found' ? [[key, entry.value] as const] : [],
    )
    if (
      found.length !== foundValues.size ||
      found.some(([key, value]) => foundValues.get(key) !== value)
    ) {
      foundValues = new Map(found)
    }
    for (const listener of listeners) listener()
  }

  // Returns the entries that this answer found.
  const settle = (
    keys: readonly string[],
    answer: ReadonlyMap<string, T | typeof lookupFailed> | null,
  ) => {
    const found = new Map<string, ReferenceEntry<T>>()
    for (const key of keys) {
      const refreshed = refreshing.delete(key)
      const shown = entries.get(key)
      const status = shown?.status
      // A key that has been forgotten meanwhile stays forgotten.
      if (status === undefined || (status !== 'loading' && !refreshed)) continue
      const value = answer === null ? lookupFailed : answer.get(key)
      if (value === lookupFailed) {
        // A failed refresh keeps what is shown.
        if (status === 'loading') entries.set(key, { status: 'failed' })
        continue
      }
      const entry: ReferenceEntry<T> =
        value === undefined
          ? { status: 'missing' }
          : {
              status: 'found',
              value:
                shown?.status === 'found' && carryOver !== undefined
                  ? carryOver(shown.value, value)
                  : value,
            }
      entries.set(key, entry)
      answeredAt.set(key, Date.now())
      if (entry.status === 'found') found.set(key, entry)
    }
    publish()
    return found
  }

  const completeFound = (found: ReadonlyMap<string, ReferenceEntry<T>>) => {
    if (complete === undefined || found.size === 0) return
    void complete([...found.keys()]).match(
      (values) => {
        for (const [key, value] of values) {
          const entry = found.get(key)
          // Skips what has been forgotten or looked up again meanwhile.
          if (entry === undefined || entries.get(key) !== entry) continue
          entries.set(key, { status: 'found', value })
        }
        publish()
      },
      // The first answer stays.
      () => undefined,
    )
  }

  const lookUpBatch = () => {
    const keys = batch
    const sent = batchNumber
    batch = []
    const current = () => keys.filter((key) => awaited.get(key) === sent)
    void lookUp(keys).match(
      (values) => {
        completeFound(settle(current(), values))
      },
      () => {
        settle(current(), null)
      },
    )
  }

  // Keys asked for in the same task go in one request.
  const enqueue = (keys: readonly string[]) => {
    if (keys.length === 0) return
    if (batch.length === 0) {
      batchNumber += 1
      queueMicrotask(lookUpBatch)
    }
    for (const key of keys) {
      const status = entries.get(key)?.status
      if (status === undefined || status === 'failed') {
        entries.set(key, { status: 'loading' })
      } else {
        refreshing.add(key)
      }
      if (!batch.includes(key)) batch.push(key)
      awaited.set(key, batchNumber)
    }
    publish()
  }

  const isStale = (key: string) => {
    const at = answeredAt.get(key)
    return (
      at !== undefined &&
      !refreshing.has(key) &&
      Date.now() - at >= staleAfterMs
    )
  }

  // Looks up what has never been looked up, and again what has gone stale.
  const request = (references: readonly string[]) => {
    enqueue(
      Array.from(new Set(references.map(keyOf))).filter(
        (key) => !entries.has(key) || isStale(key),
      ),
    )
  }

  const retry = (reference: string) => {
    const key = keyOf(reference)
    if (entries.get(key)?.status === 'failed') enqueue([key])
  }

  // For what is known to have changed: looks it up even while an earlier lookup
  // is under way, and keeps it shown meanwhile.
  const refresh = (references: readonly string[]) => {
    enqueue(
      Array.from(new Set(references.map(keyOf))).filter((key) =>
        entries.has(key),
      ),
    )
  }

  return {
    request,
    refresh,
    retry,
    subscribe: (listener: () => void) => {
      listeners.add(listener)
      return () => {
        listeners.delete(listener)
      }
    },
    get: (reference: string) => entries.get(keyOf(reference)),
    // The keys to show as links: every one looked up, except those with no
    // record.
    linkableKeys: () => linkableKeys,
    // What has been found, by key.
    foundValues: () => foundValues,
    // Resolves with the first answer, without waiting for `complete`, or with
    // null when there is nothing to show.
    load: (reference: string) => {
      request([reference])
      retry(reference)
      return new Promise<T | null>((resolve) => {
        const resolveWhenSettled = () => {
          const entry = entries.get(keyOf(reference))
          if (entry?.status === 'loading') return
          listeners.delete(resolveWhenSettled)
          resolve(entry?.status === 'found' ? entry.value : null)
        }
        listeners.add(resolveWhenSettled)
        resolveWhenSettled()
      })
    },
    // For what the app already has newer data about. It is looked up again when
    // asked for later.
    forget: (references: readonly string[]) => {
      let forgotten = false
      for (const reference of references) {
        const key = keyOf(reference)
        answeredAt.delete(key)
        refreshing.delete(key)
        forgotten = entries.delete(key) || forgotten
      }
      if (forgotten) publish()
    },
  }
}

const subscribeToNothing = () => () => undefined
const noKeys: ReadonlySet<string> = new Set()
const noValues: ReadonlyMap<string, never> = new Map<string, never>()

export function useReference<T>(
  store: Pick<ReferenceStore<T>, 'subscribe' | 'get'> | undefined,
  reference: string | null,
) {
  const getSnapshot = () =>
    reference === null ? undefined : store?.get(reference)
  return useSyncExternalStore(
    store?.subscribe ?? subscribeToNothing,
    getSnapshot,
    getSnapshot,
  )
}

export function useReferenceValues<T>(
  store: ReferenceStore<T> | undefined,
): ReadonlyMap<string, T> {
  const getSnapshot = () => store?.foundValues() ?? noValues
  return useSyncExternalStore(
    store?.subscribe ?? subscribeToNothing,
    getSnapshot,
    getSnapshot,
  )
}

export function useReferenceKeys<T>(store: ReferenceStore<T> | undefined) {
  const getSnapshot = () => store?.linkableKeys() ?? noKeys
  return useSyncExternalStore(
    store?.subscribe ?? subscribeToNothing,
    getSnapshot,
    getSnapshot,
  )
}
