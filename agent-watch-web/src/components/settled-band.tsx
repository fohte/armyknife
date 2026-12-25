import '#components/settled-band.css'

import { Button } from '@fohte/ui/button'
import { Check, X } from 'lucide-react'

import { formatMessageTime } from '#components/message-time'
import type { SettledOutcome } from '#components/settled-outcome'
import { keepFieldFocused } from '#components/use-pending-cards-layout'
import { releaseItem } from '#use-typing-in-item'

// Says above the reply box how the item being typed in was settled, and moves on
// from it.
export function SettledBand({
  outcome,
  now,
}: {
  outcome: SettledOutcome
  now?: Date | undefined
}) {
  const { kind, word, at, detail } = outcome
  const Icon =
    word === 'rejected' || word === 'no answer' || word === 'withdrawn'
      ? X
      : Check
  const time = formatMessageTime(at, now)

  return (
    <div className="settled-band">
      <div className="settled-band-content">
        <span className="settled-band-result" role="status">
          <Icon aria-hidden="true" size={13} strokeWidth={2.5} />
          <span className="settled-band-text">
            <strong>{kind}</strong>
            {` · ${word}`}
            {time === null ? '' : ` ${time}`}
            {detail === undefined ? '' : ` · ${detail}`}
          </span>
        </span>
        <Button
          type="button"
          variant="plain"
          className="settled-band-next"
          // The press must not move the focus by itself, which would shift the
          // button under the pointer on a phone.
          onMouseDown={keepFieldFocused}
          onClick={() => {
            // With no field to leave, the end of this press moves on.
            releaseItem()
            // Leaving the field moves on, and `keepFieldFocused` holds the
            // focus there through the press.
            if (document.activeElement instanceof HTMLElement) {
              document.activeElement.blur()
            }
          }}
        >
          Next item
        </Button>
      </div>
    </div>
  )
}
