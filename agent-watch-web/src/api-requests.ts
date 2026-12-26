import { err, ok, Result, ResultAsync } from 'neverthrow'

import type {
  CloseChangeStatus,
  CloseWorktreeChecks,
} from '#session-operation-types'

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null
}

function toError(error: unknown) {
  return error instanceof Error
    ? error
    : new Error('Request failed', { cause: error })
}

function isCloseChangeStatus(value: unknown): value is CloseChangeStatus {
  return (
    value === 'M' ||
    value === 'A' ||
    value === 'D' ||
    value === 'R' ||
    value === '??'
  )
}

function isCloseWorktreeChecks(value: unknown): value is CloseWorktreeChecks {
  return (
    isRecord(value) &&
    typeof value['path'] === 'string' &&
    Array.isArray(value['files']) &&
    value['files'].every((file) => typeof file === 'string') &&
    Array.isArray(value['changes']) &&
    value['changes'].every(
      (change) =>
        isRecord(change) &&
        isCloseChangeStatus(change['status']) &&
        typeof change['path'] === 'string',
    ) &&
    Array.isArray(value['commits']) &&
    value['commits'].every(
      (commit) =>
        isRecord(commit) &&
        typeof commit['sha'] === 'string' &&
        typeof commit['subject'] === 'string',
    ) &&
    typeof value['commitInspectionUnavailable'] === 'boolean' &&
    (typeof value['branch'] === 'string' || value['branch'] === null) &&
    (typeof value['merged'] === 'boolean' || value['merged'] === null) &&
    (typeof value['reason'] === 'string' || value['reason'] === null) &&
    Array.isArray(value['processes']) &&
    value['processes'].every(
      (process) =>
        isRecord(process) &&
        typeof process['pid'] === 'number' &&
        typeof process['name'] === 'string',
    ) &&
    typeof value['processInspectionUnavailable'] === 'boolean' &&
    Array.isArray(value['worktrees']) &&
    value['worktrees'].every(
      (worktree) =>
        isRecord(worktree) &&
        typeof worktree['sessionId'] === 'string' &&
        typeof worktree['path'] === 'string' &&
        Array.isArray(worktree['changes']) &&
        worktree['changes'].every(
          (change) =>
            isRecord(change) &&
            isCloseChangeStatus(change['status']) &&
            typeof change['path'] === 'string',
        ) &&
        Array.isArray(worktree['commits']) &&
        worktree['commits'].every(
          (commit) =>
            isRecord(commit) &&
            typeof commit['sha'] === 'string' &&
            typeof commit['subject'] === 'string',
        ) &&
        typeof worktree['commitInspectionUnavailable'] === 'boolean' &&
        (typeof worktree['branch'] === 'string' || worktree['branch'] === null),
    )
  )
}

export function errorFromResponse(response: Response) {
  const fallback =
    response.statusText || `Request failed (${String(response.status)})`
  return ResultAsync.fromPromise(response.text(), toError).map((body) => {
    let message = fallback
    let code: string | null = null
    let checks: CloseWorktreeChecks | undefined
    let createdTask: { id: string; number: number } | undefined
    const parsed =
      body === ''
        ? null
        : Result.fromThrowable(() => JSON.parse(body) as unknown, toError)()
    if (parsed !== null && parsed.isOk() && isRecord(parsed.value)) {
      if (typeof parsed.value['error'] === 'string') {
        message = parsed.value['error']
      }
      if (typeof parsed.value['code'] === 'string') {
        code = parsed.value['code']
      }
      if (isCloseWorktreeChecks(parsed.value['checks'])) {
        checks = parsed.value['checks']
      }
      if (
        code === 'task_link_failed' &&
        typeof parsed.value['taskId'] === 'string' &&
        typeof parsed.value['taskNumber'] === 'number'
      ) {
        createdTask = {
          id: parsed.value['taskId'],
          number: parsed.value['taskNumber'],
        }
      }
    }
    return Object.assign(new Error(message), {
      code,
      ...(checks === undefined ? {} : { checks }),
      ...(createdTask === undefined ? {} : { createdTask }),
    })
  })
}

export function jsonFromResponse<T>(
  response: Response,
  validate: (value: unknown) => value is T,
) {
  if (!response.ok) {
    return errorFromResponse(response).andThen((error) => err<T, Error>(error))
  }
  return ResultAsync.fromPromise(response.json(), toError).andThen((body) =>
    validate(body)
      ? ok<T, Error>(body)
      : err<T, Error>(new Error('The server returned an invalid response')),
  )
}

export function requestJson<T>(
  url: string,
  validate: (value: unknown) => value is T,
) {
  return ResultAsync.fromPromise(fetch(url), toError).andThen((response) =>
    jsonFromResponse(response, validate),
  )
}

// Fails only when the connection does, including while the body arrives, so a
// caller can retry that without retrying an answer of the server.
export function requestBufferedResponse(url: string) {
  return ResultAsync.fromPromise(
    fetch(url).then(
      async (response) => new Response(await response.arrayBuffer(), response),
    ),
    toError,
  )
}

export function requestUtf8Text(url: string) {
  return ResultAsync.fromPromise(fetch(url), toError).andThen((response) => {
    if (!response.ok) {
      return errorFromResponse(response).andThen((error) =>
        err<string, Error>(error),
      )
    }

    const contentType = response.headers.get('content-type') ?? ''
    const mediaType = contentType.split(';', 1)[0]?.trim().toLowerCase()
    if (mediaType === 'text/html' || mediaType === 'application/xhtml+xml') {
      return err<string, Error>(
        new Error('HTML attachments cannot be previewed as text'),
      )
    }

    return ResultAsync.fromPromise(response.arrayBuffer(), toError).andThen(
      (body) =>
        Result.fromThrowable(
          () => new TextDecoder('utf-8', { fatal: true }).decode(body),
          toError,
        )(),
    )
  })
}
