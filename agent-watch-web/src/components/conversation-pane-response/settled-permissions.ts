import type { SettledPermission } from '#types'

function isSettledPermission(value: unknown): value is SettledPermission {
  return (
    typeof value === 'object' &&
    value !== null &&
    'requestId' in value &&
    typeof value.requestId === 'string' &&
    'outcome' in value &&
    (value.outcome === 'approved' ||
      value.outcome === 'rejected' ||
      value.outcome === 'no answer') &&
    'settledAt' in value &&
    typeof value.settledAt === 'string'
  )
}

export function hasValidOptionalSettledPermissions(
  value: Record<string, unknown>,
): boolean {
  const permissions = value['settledPermissions']
  return (
    permissions === undefined ||
    (Array.isArray(permissions) && permissions.every(isSettledPermission))
  )
}
