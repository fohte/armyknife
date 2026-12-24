import type {
  PullRequest,
  SessionTask,
  WaitingItem,
  WorkTypeDisplay,
} from '#types'

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null
}

export function isWorkTypeDisplay(value: unknown): value is WorkTypeDisplay {
  return (
    isRecord(value) &&
    typeof value['icon'] === 'string' &&
    (value['color'] === null || typeof value['color'] === 'string')
  )
}

export function isSessionTask(value: unknown): value is SessionTask {
  return (
    isRecord(value) &&
    typeof value['id'] === 'string' &&
    typeof value['number'] === 'number' &&
    typeof value['title'] === 'string' &&
    (value['priority'] === null || typeof value['priority'] === 'number') &&
    (value['priorityOrder'] === undefined ||
      typeof value['priorityOrder'] === 'number') &&
    (value['isClosed'] === undefined ||
      typeof value['isClosed'] === 'boolean') &&
    (value['updatedAt'] === undefined ||
      value['updatedAt'] === null ||
      typeof value['updatedAt'] === 'string')
  )
}

export function isWaitingItem(value: unknown): value is WaitingItem {
  if (!isRecord(value)) return false
  const document = value['document']
  return (
    typeof value['kind'] === 'string' &&
    typeof value['since'] === 'string' &&
    (value['title'] === undefined || typeof value['title'] === 'string') &&
    (value['seq'] === undefined || typeof value['seq'] === 'number') &&
    (value['requestId'] === undefined ||
      typeof value['requestId'] === 'string') &&
    (value['tool'] === undefined || typeof value['tool'] === 'string') &&
    (document === undefined ||
      (isRecord(document) &&
        typeof document['id'] === 'string' &&
        typeof document['kind'] === 'string' &&
        isRecord(document['target'])))
  )
}

export function isPullRequest(value: unknown): value is PullRequest {
  return (
    isRecord(value) &&
    typeof value['number'] === 'number' &&
    typeof value['state'] === 'string' &&
    (value['owner'] === undefined || typeof value['owner'] === 'string') &&
    (value['repo'] === undefined || typeof value['repo'] === 'string') &&
    (value['title'] === undefined || typeof value['title'] === 'string') &&
    (value['url'] === undefined || typeof value['url'] === 'string') &&
    (value['headSha'] === undefined ||
      value['headSha'] === null ||
      typeof value['headSha'] === 'string') &&
    (value['mergeable'] === undefined ||
      value['mergeable'] === 'MERGEABLE' ||
      value['mergeable'] === 'CONFLICTING' ||
      value['mergeable'] === 'UNKNOWN') &&
    (value['ciState'] === undefined ||
      value['ciState'] === 'Waiting' ||
      value['ciState'] === 'InProgress' ||
      value['ciState'] === 'Successful' ||
      value['ciState'] === 'Failed' ||
      value['ciState'] === 'Unknown') &&
    (value['closedAt'] === undefined ||
      typeof value['closedAt'] === 'string') &&
    (value['isCurrentBranch'] === undefined ||
      typeof value['isCurrentBranch'] === 'boolean')
  )
}
