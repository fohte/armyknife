import '#components/conversation-pane-view.css'

import { Button } from '@fohte/ui/button'
import { ArrowDown } from 'lucide-react'
import type { Ref } from 'react'

export function BackToLatestButton({
  ref,
  onClick,
}: {
  ref?: Ref<HTMLButtonElement>
  onClick: () => void
}) {
  return (
    <Button
      ref={ref}
      className="conversation-back-to-latest"
      type="button"
      variant="outline"
      size="icon"
      aria-label="Back to latest"
      title="Back to latest"
      onClick={onClick}
    >
      <ArrowDown aria-hidden="true" size={16} />
    </Button>
  )
}
