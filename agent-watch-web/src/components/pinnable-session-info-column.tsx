import type { ComponentProps } from 'react'

import { SessionInfoColumn } from '#components/session-info-column'
import { useSessionInfoLayout } from '#session-info-layout'

// Subscribes here so that a resize does not render the whole conversation pane.
export function PinnableSessionInfoColumn(
  props: Omit<ComponentProps<typeof SessionInfoColumn>, 'layout'>,
) {
  return <SessionInfoColumn {...props} layout={useSessionInfoLayout()} />
}
