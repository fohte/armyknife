import { useRef } from 'react'

import { reuseEqualValue } from '#components/conversation-message-sharing'
import type { Session, SessionLinkTarget } from '#types'

export function useSessionLinkTargets(
  sessions: readonly Session[],
): readonly SessionLinkTarget[] {
  const targetsRef = useRef<readonly SessionLinkTarget[] | null>(null)
  // Omitting elapsed time keeps timer ticks from invalidating the provider's session-link context.
  const nextTargets = sessions.map(
    ({ id, task, repo, title, category, kind, preview }) => ({
      id,
      task:
        task === null ? null : { number: task.number, priority: task.priority },
      repo,
      title,
      category,
      kind,
      preview,
    }),
  )
  targetsRef.current = reuseEqualValue(targetsRef.current, nextTargets)
  return targetsRef.current
}
