import '#components/conversation-pane-view.css'

import { Button } from '@fohte/ui/button'
import { Kbd } from '@fohte/ui/kbd'
import { Tooltip, TooltipContent, TooltipTrigger } from '@fohte/ui/tooltip'
import { ArrowDown } from 'lucide-react'
import type { Ref } from 'react'

export function BackToLatestButton({
  ref,
  onClick,
  isMobile = false,
  tooltipOpen,
}: {
  ref?: Ref<HTMLButtonElement>
  onClick: () => void
  isMobile?: boolean
  tooltipOpen?: boolean
}) {
  return (
    <Tooltip
      disabled={isMobile}
      {...(tooltipOpen === undefined ? {} : { open: tooltipOpen })}
    >
      <TooltipTrigger
        ref={ref}
        // The trigger's own slot name would detach the CSS of the button.
        data-slot="button"
        delay={200}
        render={
          <Button
            className="conversation-back-to-latest"
            type="button"
            variant="outline"
            size="icon"
            aria-label="Back to latest"
            onClick={onClick}
          >
            <ArrowDown aria-hidden="true" size={16} />
          </Button>
        }
      />
      <TooltipContent
        className="conversation-back-to-latest-tooltip"
        align="end"
        sideOffset={8}
      >
        Back to latest
        <Kbd>⌘↓</Kbd>
      </TooltipContent>
    </Tooltip>
  )
}
