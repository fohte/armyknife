import { Button } from '@fohte/ui/button'

import { PendingTitle, PendingTitleScope } from '#components/pending-card-title'
import {
  kindOf,
  laterNoteOf,
  type PendingGroup,
  type PendingItem,
  titleOf,
} from '#components/pending-cards-model'

function PendingCardRow({
  item,
  onSelect,
}: {
  item: PendingItem
  onSelect: (key: string) => void
}) {
  const note = laterNoteOf(item)
  return (
    <div className="pending-card-row">
      <PendingTitleScope item={item}>
        {/* The button lies under the content, as it cannot contain the blocks
            of the title. */}
        <div className="pending-card-row-head">
          <Button
            type="button"
            variant="plain"
            className="pending-card-row-trigger"
            data-pending-key={item.key}
            aria-label={[kindOf(item), titleOf(item), note]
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
              {note === '' ? null : <span>{note}</span>}
            </span>
            <span className="pending-card-row-chevron" aria-hidden="true">
              ▸
            </span>
          </span>
        </div>
      </PendingTitleScope>
    </div>
  )
}

export function PendingCardList({
  groups,
  onSelect,
  onSelectSession,
}: {
  groups: readonly PendingGroup[]
  onSelect: (key: string) => void
  onSelectSession: (id: string) => void
}) {
  return (
    <div className="pending-cards-list">
      {groups.map((group) => (
        <section
          key={group.id}
          className="pending-cards-group"
          aria-label={group.own ? 'This session' : group.title}
        >
          {!group.own ? (
            <a
              className="pending-cards-group-heading"
              href={`#${encodeURIComponent(group.id)}`}
              onClick={(event) => {
                event.preventDefault()
                onSelectSession(group.id)
              }}
            >
              <span className="pending-cards-group-title">{group.title}</span>
              <span className="pending-cards-group-arrow" aria-hidden="true">
                ↗
              </span>
            </a>
          ) : groups.length > 1 ? (
            <h3 className="pending-cards-group-heading">This session</h3>
          ) : null}
          {group.items.map((item) => (
            <PendingCardRow key={item.key} item={item} onSelect={onSelect} />
          ))}
        </section>
      ))}
    </div>
  )
}
