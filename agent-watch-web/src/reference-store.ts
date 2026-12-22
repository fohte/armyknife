import type { ResultAsync } from 'neverthrow'
import { useSyncExternalStore } from 'react'

// What is known about one thing that conversations refer to.
export type ReferenceEntry<T> =
  | { status: 'loading' }
  | { status: 'found'; value: T }
  | { status: 'missing' }
  | { status: 'failed' }

type ReferenceAnswer<T> = ResultAsync<ReadonlyMap<string, T>, unknown>

export type ReferenceStore<T> = ReturnType<typeof createReferenceStore<T>>

// Each kind of reference has a store of its own, so that a slow kind delays no
// other.
export function createReferenceStore<T>({
  lookUp,
  complete,
  keyOf = (reference) => reference,
}: {
  // Looks the keys up in one request. A key the answer lacks has no record.
  lookUp: (keys: string[]) => ReferenceAnswer<T>
  // Answers again for the found keys, with what `lookUp` did not wait for.
  complete?: (keys: string[]) => ReferenceAnswer<T>
  // Gives references written differently the same key.
  keyOf?: (reference: string) => string
}) {
  const entries = new Map<string, ReferenceEntry<T>>()
  const listeners = new Set<() => void>()
  let linkableKeys: ReadonlySet<string> = new Set()
  let batch: string[] = []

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
    for (const listener of listeners) listener()
  }

  // Returns the entries that this answer found.
  const settle = (
    keys: readonly string[],
    answer: ReadonlyMap<string, T> | null,
  ) => {
    const found = new Map<string, ReferenceEntry<T>>()
    for (const key of keys) {
      // A key that has been forgotten meanwhile stays forgotten.
      if (entries.get(key)?.status !== 'loading') continue
      const value = answer?.get(key)
      const entry: ReferenceEntry<T> =
        value === undefined
          ? { status: answer === null ? 'failed' : 'missing' }
          : { status: 'found', value }
      entries.set(key, entry)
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
    batch = []
    void lookUp(keys).match(
      (values) => {
        completeFound(settle(keys, values))
      },
      () => {
        settle(keys, null)
      },
    )
  }

  // Keys asked for in the same task go in one request.
  const enqueue = (keys: readonly string[]) => {
    if (keys.length === 0) return
    if (batch.length === 0) queueMicrotask(lookUpBatch)
    for (const key of keys) {
      entries.set(key, { status: 'loading' })
      batch.push(key)
    }
    publish()
  }

  // Looks up what has never been looked up.
  const request = (references: readonly string[]) => {
    enqueue(
      Array.from(new Set(references.map(keyOf))).filter(
        (key) => !entries.has(key),
      ),
    )
  }

  const retry = (reference: string) => {
    const key = keyOf(reference)
    if (entries.get(key)?.status === 'failed') enqueue([key])
  }

  return {
    request,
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
        forgotten = entries.delete(keyOf(reference)) || forgotten
      }
      if (forgotten) publish()
    },
  }
}

const subscribeToNothing = () => () => undefined
const noKeys: ReadonlySet<string> = new Set()

export function useReference<T>(
  store: Pick<ReferenceStore<T>, 'subscribe' | 'get'> | undefined,
  reference: string | null,
) {
  const getEntry = () =>
    reference === null ? undefined : store?.get(reference)
  return useSyncExternalStore(
    store?.subscribe ?? subscribeToNothing,
    getEntry,
    getEntry,
  )
}

export function useReferenceKeys<T>(store: ReferenceStore<T> | undefined) {
  return useSyncExternalStore(
    store?.subscribe ?? subscribeToNothing,
    () => store?.linkableKeys() ?? noKeys,
  )
}
