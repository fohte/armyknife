import { createContext } from 'react'

import {
  createReferenceStore,
  lookupFailed,
  type ReferenceStore,
} from '#reference-store'
import { isSession } from '#session-feed'
import { requestPostJson } from '#session-operation-http'
import type { Session } from '#types'

export type ReferencedTask = {
  number: number
  title: string
  state: 'todo' | 'completed' | 'not_planned' | 'duplicate'
  priority: number | null
  labels: string[]
}

export type ReferencedGithubItem = {
  reference: string
  title: string
} & (
  | { kind: 'pull_request'; state: 'open' | 'draft' | 'merged' | 'closed' }
  | { kind: 'issue'; state: 'open' | 'closed' }
)

// A proposal or to-do of a session, keyed `<session-id>/proposal-<number>` or
// `<session-id>/todo-<number>`.
export type ReferencedCard = {
  reference: string
  title: string
  state: 'waiting' | 'answered' | 'done' | 'withdrawn'
  resolvedAt?: string
  // Proposals only.
  options?: { label: string; chosen: boolean }[]
  // To-dos only.
  detail?: string
  // Set on a rejected to-do, whose state is `done`.
  rejected?: boolean
}

type ReferencedTaskId = {
  id: string
  number: number
}

// The sessions related to a tq task, in no particular order.
type ReferencedTaskSessions = {
  number: number
  sessions: Session[]
}

export type ReferencedItems = {
  tasks: ReferenceStore<ReferencedTask>
  // Keyed by the UUID of a task.
  taskIds: ReferenceStore<ReferencedTaskId>
  taskSessions: ReferenceStore<ReferencedTaskSessions>
  github: ReferenceStore<ReferencedGithubItem>
  cards: ReferenceStore<ReferencedCard>
}

// Null outside the app, where references to these stay as written.
export const ReferencedItemsContext = createContext<ReferencedItems | null>(
  null,
)

// The age at which the server asks tq and GitHub again.
const staleAfterMs = 60_000

const taskStates: readonly unknown[] = [
  'todo',
  'completed',
  'not_planned',
  'duplicate',
]
const issueStates: readonly unknown[] = ['open', 'closed']
const pullRequestStates: readonly unknown[] = [
  'open',
  'draft',
  'merged',
  'closed',
]

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null
}

function isReferencedTask(value: unknown): value is ReferencedTask {
  return (
    isRecord(value) &&
    typeof value['number'] === 'number' &&
    typeof value['title'] === 'string' &&
    taskStates.includes(value['state']) &&
    (value['priority'] === null || typeof value['priority'] === 'number') &&
    Array.isArray(value['labels']) &&
    value['labels'].every((label) => typeof label === 'string')
  )
}

function isReferencedTaskId(value: unknown): value is ReferencedTaskId {
  return (
    isRecord(value) &&
    typeof value['id'] === 'string' &&
    typeof value['number'] === 'number'
  )
}

function isReferencedTaskSessions(
  value: unknown,
): value is ReferencedTaskSessions {
  return (
    isRecord(value) &&
    typeof value['number'] === 'number' &&
    Array.isArray(value['sessions']) &&
    value['sessions'].every(isSession)
  )
}

function isReferencedGithubItem(value: unknown): value is ReferencedGithubItem {
  return (
    isRecord(value) &&
    typeof value['reference'] === 'string' &&
    typeof value['title'] === 'string' &&
    ((value['kind'] === 'issue' && issueStates.includes(value['state'])) ||
      (value['kind'] === 'pull_request' &&
        pullRequestStates.includes(value['state'])))
  )
}

const cardStates: readonly unknown[] = [
  'waiting',
  'answered',
  'done',
  'withdrawn',
]

function isOption(value: unknown) {
  return (
    isRecord(value) &&
    typeof value['label'] === 'string' &&
    typeof value['chosen'] === 'boolean'
  )
}

function isReferencedCard(value: unknown): value is ReferencedCard {
  if (!isRecord(value)) return false
  const { resolvedAt, options, detail, rejected } = value
  return (
    typeof value['reference'] === 'string' &&
    typeof value['title'] === 'string' &&
    cardStates.includes(value['state']) &&
    (rejected === undefined || typeof rejected === 'boolean') &&
    (resolvedAt === undefined || typeof resolvedAt === 'string') &&
    (options === undefined ||
      (Array.isArray(options) && options.every(isOption))) &&
    (detail === undefined || typeof detail === 'string')
  )
}

// Each kind is asked for on its own, so that a slow or failing one holds back no
// other.
function lookUp<T>(
  kind: 'tasks' | 'taskIds' | 'taskSessions' | 'github' | 'cards',
  keys: readonly (number | string)[],
  isItem: (value: unknown) => value is T,
  keyOfItem: (item: T) => string,
) {
  type Answers = Record<typeof kind, { found: T[]; failed: unknown[] }>
  const isAnswers = (value: unknown): value is Answers => {
    const answer = isRecord(value) ? value[kind] : undefined
    return (
      isRecord(answer) &&
      Array.isArray(answer['found']) &&
      answer['found'].every(isItem) &&
      Array.isArray(answer['failed'])
    )
  }
  return requestPostJson('/api/references', isAnswers, {
    payload: { [kind]: keys, wait: true },
  }).map((answers) => {
    const { found, failed } = answers[kind]
    return new Map<string, T | typeof lookupFailed>([
      ...failed.map((key) => [String(key), lookupFailed] as const),
      ...found.map((item) => [keyOfItem(item), item] as const),
    ])
  })
}

export function createReferencedItemStores(): ReferencedItems {
  return {
    tasks: createReferenceStore<ReferencedTask>({
      lookUp: (numbers) =>
        lookUp('tasks', numbers.map(Number), isReferencedTask, (task) =>
          String(task.number),
        ),
      staleAfterMs,
    }),
    // The number of a task never changes, so an answer does not go stale.
    taskIds: createReferenceStore<ReferencedTaskId>({
      lookUp: (ids) =>
        lookUp('taskIds', ids, isReferencedTaskId, (task) => task.id),
      keyOf: (id) => id.toLowerCase(),
    }),
    taskSessions: createReferenceStore<ReferencedTaskSessions>({
      lookUp: (numbers) =>
        lookUp(
          'taskSessions',
          numbers.map(Number),
          isReferencedTaskSessions,
          (task) => String(task.number),
        ),
      staleAfterMs,
    }),
    github: createReferenceStore<ReferencedGithubItem>({
      lookUp: (references) =>
        lookUp(
          'github',
          references,
          isReferencedGithubItem,
          (item) => item.reference,
        ),
      // GitHub ignores the case of owner and repository names.
      keyOf: (reference) => reference.toLowerCase(),
      staleAfterMs,
    }),
    cards: createReferenceStore<ReferencedCard>({
      lookUp: (keys) =>
        lookUp('cards', keys, isReferencedCard, (card) => card.reference),
      // A card changes as soon as the user answers it, and reading one is cheap.
      staleAfterMs: 0,
    }),
  }
}
