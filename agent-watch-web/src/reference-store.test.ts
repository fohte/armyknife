import { errAsync, okAsync, ResultAsync } from 'neverthrow'
import { expect, it, onTestFinished, vi } from 'vitest'

import { createReferenceStore, lookupFailed } from '#reference-store'

type LookUp = (
  keys: string[],
) => ResultAsync<ReadonlyMap<string, string>, unknown>

const found = (value: string) => okAsync(new Map([['known', value]]))

function deferredAnswer() {
  let resolve: (values: ReadonlyMap<string, string>) => void = () => undefined
  const answer = ResultAsync.fromSafePromise(
    new Promise<ReadonlyMap<string, string>>((resolver) => {
      resolve = resolver
    }),
  )
  return { answer, resolve }
}

const flushAnswers = () => new Promise((resolve) => setTimeout(resolve))

it('looks up the keys asked for in one task with a single request', async () => {
  const lookUp = vi.fn<LookUp>(() => found('Known page'))
  const complete = vi.fn<LookUp>(() => okAsync(new Map()))
  const store = createReferenceStore({
    lookUp,
    complete,
    keyOf: (reference) => reference.toLowerCase(),
  })

  store.request(['KNOWN'])
  store.request(['unknown', 'known'])
  const loaded = await store.load('known')

  const getActual = () => ({
    lookedUp: lookUp.mock.calls,
    completed: complete.mock.calls,
    loaded,
    known: store.get('Known'),
    unknown: store.get('unknown'),
    linkable: [...store.linkableKeys()],
  })
  expect(getActual()).toEqual({
    lookedUp: [[['known', 'unknown']]],
    completed: [[['known']]],
    loaded: 'Known page',
    known: { status: 'found', value: 'Known page' },
    unknown: { status: 'missing' },
    linkable: ['known'],
  })
})

it('looks up a failed key again only when retried', async () => {
  const lookUp = vi
    .fn<LookUp>()
    .mockReturnValueOnce(errAsync('unavailable'))
    .mockReturnValueOnce(found('Known page'))
  const store = createReferenceStore({ lookUp })

  const first = await store.load('known')
  store.request(['known'])
  const failed = store.get('known')
  store.retry('known')
  const second = await store.load('known')

  const getActual = () => ({
    first,
    failed,
    second,
    lookedUp: lookUp.mock.calls,
  })
  expect(getActual()).toEqual({
    first: null,
    failed: { status: 'failed' },
    second: 'Known page',
    lookedUp: [[['known']], [['known']]],
  })
})

it('fails only the keys that the answer could not look up', async () => {
  const store = createReferenceStore<string>({
    lookUp: () =>
      okAsync(
        new Map<string, string | typeof lookupFailed>([
          ['known', 'Known page'],
          ['broken', lookupFailed],
        ]),
      ),
  })

  store.request(['known', 'broken', 'unknown'])
  await flushAnswers()

  const getActual = () => ({
    known: store.get('known'),
    broken: store.get('broken'),
    unknown: store.get('unknown'),
  })
  expect(getActual()).toEqual({
    known: { status: 'found', value: 'Known page' },
    broken: { status: 'failed' },
    unknown: { status: 'missing' },
  })
})

it('looks up a stale key again, showing the old answer until a new one', async () => {
  onTestFinished(() => {
    vi.useRealTimers()
  })
  const second = deferredAnswer()
  const lookUp = vi
    .fn<LookUp>()
    .mockReturnValueOnce(found('Known page'))
    .mockReturnValueOnce(second.answer)
    .mockReturnValueOnce(errAsync('unavailable'))
  const store = createReferenceStore({ lookUp, staleAfterMs: 60_000 })
  const requestAt = async (time: number) => {
    vi.setSystemTime(time)
    store.request(['known'])
    await flushAnswers()
    return { entry: store.get('known'), lookUps: lookUp.mock.calls.length }
  }

  const first = await requestAt(0)
  const fresh = await requestAt(59_999)
  const whileRefreshing = await requestAt(60_000)
  second.resolve(new Map([['known', 'Renamed page']]))
  await flushAnswers()
  const refreshed = store.get('known')
  const afterFailure = await requestAt(120_000)

  const getActual = () => ({
    first,
    fresh,
    whileRefreshing,
    refreshed,
    afterFailure,
  })
  const known = { status: 'found', value: 'Known page' }
  const renamed = { status: 'found', value: 'Renamed page' }
  expect(getActual()).toEqual({
    first: { entry: known, lookUps: 1 },
    fresh: { entry: known, lookUps: 1 },
    whileRefreshing: { entry: known, lookUps: 2 },
    refreshed: renamed,
    afterFailure: { entry: renamed, lookUps: 3 },
  })
})

it('refreshes a key, ignoring the answer of the lookup it replaces', async () => {
  const older = deferredAnswer()
  const newer = deferredAnswer()
  const lookUp = vi
    .fn<LookUp>()
    .mockReturnValueOnce(older.answer)
    .mockReturnValueOnce(newer.answer)
  const store = createReferenceStore({ lookUp })

  store.request(['known'])
  await flushAnswers()
  store.refresh(['known', 'never asked'])
  await flushAnswers()
  newer.resolve(new Map([['known', 'Newer page']]))
  await flushAnswers()
  older.resolve(new Map([['known', 'Older page']]))
  await flushAnswers()

  const getActual = () => ({
    entry: store.get('known'),
    lookedUp: lookUp.mock.calls,
  })
  expect(getActual()).toEqual({
    entry: { status: 'found', value: 'Newer page' },
    lookedUp: [[['known']], [['known']]],
  })
})

it('fails a key whose refresh fails before any answer', async () => {
  const lookUp = vi
    .fn<LookUp>()
    .mockReturnValueOnce(deferredAnswer().answer)
    .mockReturnValueOnce(errAsync('unavailable'))
  const store = createReferenceStore({ lookUp })

  store.request(['known'])
  await flushAnswers()
  store.refresh(['known'])
  await flushAnswers()

  expect(store.get('known')).toEqual({ status: 'failed' })
})

it('drops the answer for a key forgotten during its lookup', async () => {
  const store = createReferenceStore({ lookUp: () => found('Known page') })

  store.request(['known', 'unknown'])
  store.forget(['known'])
  await store.load('unknown')

  const getActual = () => ({
    known: store.get('known'),
    linkable: [...store.linkableKeys()],
  })
  expect(getActual()).toEqual({ known: undefined, linkable: [] })
})

it('looks up again a key that was forgotten', async () => {
  const lookUp = vi.fn<LookUp>(() => found('Known page'))
  const store = createReferenceStore({ lookUp })

  await store.load('known')
  store.forget(['known'])
  const forgotten = store.get('known')
  await store.load('known')

  const getActual = () => ({ forgotten, lookedUp: lookUp.mock.calls })
  expect(getActual()).toEqual({
    forgotten: undefined,
    lookedUp: [[['known']], [['known']]],
  })
})

it.each<[string, ReturnType<LookUp>, string]>([
  [
    'replaces the first answer with the complete one',
    found('Known page with tasks'),
    'Known page with tasks',
  ],
  [
    'keeps the first answer when completing it fails',
    errAsync('unavailable'),
    'Known page',
  ],
])('%s', async (_, completion, value) => {
  const complete = vi.fn<LookUp>(() => completion)
  const store = createReferenceStore({
    lookUp: () => found('Known page'),
    complete,
  })

  const loaded = await store.load('known')
  await flushAnswers()

  const getActual = () => ({
    loaded,
    completed: complete.mock.calls,
    entry: store.get('known'),
  })
  expect(getActual()).toEqual({
    loaded: 'Known page',
    completed: [[['known']]],
    entry: { status: 'found', value },
  })
})

it('ignores a completion that arrives after its key was looked up again', async () => {
  const stale = deferredAnswer()
  const complete = vi
    .fn<LookUp>()
    .mockReturnValueOnce(stale.answer)
    .mockReturnValueOnce(found('Newer page'))
  const store = createReferenceStore({
    lookUp: () => found('Known page'),
    complete,
  })

  await store.load('known')
  store.forget(['known'])
  await store.load('known')
  await flushAnswers()
  stale.resolve(new Map([['known', 'Stale page']]))
  await flushAnswers()

  expect(store.get('known')).toEqual({ status: 'found', value: 'Newer page' })
})
