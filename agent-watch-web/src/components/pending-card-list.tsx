import { Button } from '@fohte/ui/button'

import { PendingTitle, PendingTitleScope } from '#components/pending-card-title'
import {
  kindOf,
  laterNoteOf,
  type PendingItem,
  senderOf,
  titleOf,
} from '#components/pending-cards-model'

export function PendingCardList({
  items,
  onSelect,
}: {
  items: readonly PendingItem[]
  onSelect: (key: string) => void
}) {
  return (
    <div className="pending-cards-list">
      {items.map((item) => {
        const sender = senderOf(item)
        const sub = [
          sender.own ? '' : `From ${sender.title}`,
          laterNoteOf(item),
        ]
          .filter((part) => part !== '')
          .join(' · ')
        return (
          <div className="pending-card-row" key={item.key}>
            <PendingTitleScope item={item}>
              {/* The button lies under the content, as it cannot contain the
                  blocks of the title. */}
              <div className="pending-card-row-head">
                <Button
                  type="button"
                  variant="plain"
                  className="pending-card-row-trigger"
                  data-pending-key={item.key}
                  aria-label={[kindOf(item), titleOf(item), sub]
                    .filter((part) => part !== '')
                    .join(' ')}
                  onClick={() => {
                    onSelect(item.key)
                  }}
                />
                <span className="pending-card-row-content">
                  <span className="pending-card-row-kind">{kindOf(item)}</span>
                  <span className="pending-card-row-heading">
                    <strong>
                      <PendingTitle item={item} as="still" />
                    </strong>
                    {sub === '' ? null : <span>{sub}</span>}
                  </span>
                  <span className="pending-card-row-chevron" aria-hidden="true">
                    ▸
                  </span>
                </span>
              </div>
            </PendingTitleScope>
          </div>
        )
      })}
    </div>
  )
}
