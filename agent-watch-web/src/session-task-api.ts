import { requestJson } from '#api-requests'
import { requestPostJson } from '#session-operation-http'

export type LinkableTask = { id: string; number: number; title: string }

export type OpenTqTask = LinkableTask & {
  priority?: number
  project?: string
  updatedAt: string | null
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null
}

function isOpenTqTask(value: unknown): value is OpenTqTask {
  return (
    isRecord(value) &&
    typeof value['id'] === 'string' &&
    typeof value['number'] === 'number' &&
    typeof value['title'] === 'string' &&
    (value['priority'] === undefined ||
      typeof value['priority'] === 'number') &&
    (value['project'] === undefined || typeof value['project'] === 'string') &&
    (value['updatedAt'] === null || typeof value['updatedAt'] === 'string')
  )
}

function isOpenTqTasksResponse(
  value: unknown,
): value is { tasks: OpenTqTask[] } {
  return (
    isRecord(value) &&
    Array.isArray(value['tasks']) &&
    value['tasks'].every(isOpenTqTask)
  )
}

function isCreatedTask(
  value: unknown,
): value is { taskId: string; taskNumber: number } {
  return (
    isRecord(value) &&
    typeof value['taskId'] === 'string' &&
    typeof value['taskNumber'] === 'number'
  )
}

function isOk(value: unknown): value is { ok: true } {
  return isRecord(value) && value['ok'] === true
}

export function getOpenTqTasks(query: string) {
  const search = query.trim()
  const queryString =
    search === '' ? '' : `?${new URLSearchParams({ q: search }).toString()}`
  return requestJson(`/api/tq-tasks${queryString}`, isOpenTqTasksResponse).map(
    ({ tasks }) => tasks,
  )
}

const sessionTaskUrl = (sessionId: string) =>
  `/api/sessions/${encodeURIComponent(sessionId)}/task`

type CreateSessionTaskError = Error & {
  // The task that was created but could not be linked to the session.
  createdTask?: { id: string; number: number }
}

export function createSessionTask(sessionId: string, title: string) {
  return requestPostJson(sessionTaskUrl(sessionId), isCreatedTask, {
    payload: { type: 'create', title },
  })
    .map(({ taskId, taskNumber }) => ({ id: taskId, number: taskNumber }))
    .mapErr((error): CreateSessionTaskError => error)
}

export function linkSessionTask(sessionId: string, taskId: string) {
  return requestPostJson(sessionTaskUrl(sessionId), isOk, {
    payload: { type: 'link', taskId },
  }).map(() => undefined)
}
