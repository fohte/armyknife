import type { useSessionWorkType } from '#components/use-session-work-type'

export function createEmptySessionWorkType(): ReturnType<
  typeof useSessionWorkType
> {
  return {
    status: null,
    workTypes: [],
    skillModifiedAt: null,
    pending: false,
    setWorkType: () => undefined,
  }
}
