import { requestJson } from '#api-requests'

export type WaitCandidateRecord = {
  kind: 'task' | 'issue' | 'pull_request'
  reference: string
  title: string
  state: string
  isResolved: boolean
  number?: number
  priority?: number
  parentTaskNumber?: number
  repository?: string
  ciState?: string
}

type WaitCandidatesResponse = {
  related: WaitCandidateRecord[]
  search: WaitCandidateRecord[]
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null
}

function isWaitCandidateRecord(value: unknown): value is WaitCandidateRecord {
  return (
    isRecord(value) &&
    (value['kind'] === 'task' ||
      value['kind'] === 'issue' ||
      value['kind'] === 'pull_request') &&
    typeof value['reference'] === 'string' &&
    typeof value['title'] === 'string' &&
    typeof value['state'] === 'string' &&
    typeof value['isResolved'] === 'boolean' &&
    (value['number'] === undefined || typeof value['number'] === 'number') &&
    (value['priority'] === undefined ||
      typeof value['priority'] === 'number') &&
    (value['parentTaskNumber'] === undefined ||
      typeof value['parentTaskNumber'] === 'number') &&
    (value['repository'] === undefined ||
      typeof value['repository'] === 'string') &&
    (value['ciState'] === undefined || typeof value['ciState'] === 'string')
  )
}

function isWaitCandidatesResponse(
  value: unknown,
): value is WaitCandidatesResponse {
  return (
    isRecord(value) &&
    Array.isArray(value['related']) &&
    value['related'].every(isWaitCandidateRecord) &&
    Array.isArray(value['search']) &&
    value['search'].every(isWaitCandidateRecord)
  )
}

export function getWaitCandidates(sessionId: string, query: string) {
  const search = query.trim()
  const queryString =
    search === '' ? '' : `?${new URLSearchParams({ q: search }).toString()}`
  return requestJson(
    `/api/sessions/${encodeURIComponent(sessionId)}/wait-candidates${queryString}`,
    isWaitCandidatesResponse,
  )
}
