import { requestJson } from '#api-requests'
import { requestPostJson } from '#session-operation-http'

export type WorkTypeDeliveryStatus =
  | 'not_persistent'
  | 'ending'
  | 'unsupported_engine'
  | 'error'
  | 'delivering'
  | 'pending'
  | 'applied'

export type WorkTypeStatus = {
  session_id: string
  engine: 'claude' | 'codex'
  work_type: string | null
  pinned: boolean
  persistent: boolean | null
  current_skill_path: string | null
  current_skill_version: string | null
  version_in_context: string | null
  context_skill_name: string | null
  injected_at: string | null
  delivery_next_part: number | null
  delivery_parts: number | null
  error: string | null
  status: WorkTypeDeliveryStatus
}

export type WorkTypeOption = {
  name: string
  persistent: boolean
}

export type WorkTypeResponse = {
  status: WorkTypeStatus
  workTypes: WorkTypeOption[]
  skillModifiedAt: string | null
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
}

function isNullableString(value: unknown): value is string | null {
  return value === null || typeof value === 'string'
}

function isWorkTypeStatus(value: unknown): value is WorkTypeStatus {
  if (!isRecord(value)) return false
  return (
    typeof value['session_id'] === 'string' &&
    (value['engine'] === 'claude' || value['engine'] === 'codex') &&
    isNullableString(value['work_type']) &&
    typeof value['pinned'] === 'boolean' &&
    (typeof value['persistent'] === 'boolean' ||
      value['persistent'] === null) &&
    isNullableString(value['current_skill_path']) &&
    isNullableString(value['current_skill_version']) &&
    isNullableString(value['version_in_context']) &&
    isNullableString(value['context_skill_name']) &&
    isNullableString(value['injected_at']) &&
    (typeof value['delivery_next_part'] === 'number' ||
      value['delivery_next_part'] === null) &&
    (typeof value['delivery_parts'] === 'number' ||
      value['delivery_parts'] === null) &&
    isNullableString(value['error']) &&
    (value['status'] === 'not_persistent' ||
      value['status'] === 'ending' ||
      value['status'] === 'unsupported_engine' ||
      value['status'] === 'error' ||
      value['status'] === 'delivering' ||
      value['status'] === 'pending' ||
      value['status'] === 'applied')
  )
}

function isWorkTypeOption(value: unknown): value is WorkTypeOption {
  return (
    isRecord(value) &&
    typeof value['name'] === 'string' &&
    typeof value['persistent'] === 'boolean'
  )
}

function isWorkTypeOptions(value: unknown): value is WorkTypeOption[] {
  return Array.isArray(value) && value.every(isWorkTypeOption)
}

function isWorkTypeResponse(value: unknown): value is WorkTypeResponse {
  return (
    isRecord(value) &&
    isWorkTypeStatus(value['status']) &&
    isNullableString(value['skillModifiedAt']) &&
    isWorkTypeOptions(value['workTypes'])
  )
}

export function loadSessionWorkType(sessionId: string) {
  return requestJson(
    `/api/sessions/${encodeURIComponent(sessionId)}/work-type`,
    isWorkTypeResponse,
  )
}

export function updateSessionWorkType(
  sessionId: string,
  workType: string | null,
) {
  return requestPostJson(
    `/api/sessions/${encodeURIComponent(sessionId)}/work-type`,
    isWorkTypeResponse,
    { payload: { workType } },
  )
}
