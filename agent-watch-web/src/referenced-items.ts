import { createContext } from 'react'

import {
  createReferenceStore,
  lookupFailed,
  type ReferenceStore,
} from '#reference-store'
import { requestPostJson } from '#session-operation-http'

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

export type ReferencedItems = {
  tasks: ReferenceStore<ReferencedTask>
  github: ReferenceStore<ReferencedGithubItem>
}

// Null outside the app, where tasks and GitHub items stay as written.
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

// Each kind is asked for on its own, so that a slow or failing one holds back no
// other.
function lookUp<T>(
  kind: 'tasks' | 'github',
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
  }
}
