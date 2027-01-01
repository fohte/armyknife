import { memo } from 'react'

import type { PaletteGroup, PaletteItem } from '#command-palette-model'
import {
  itemColor,
  itemIcon,
  itemMarkedText,
} from '#components/command-palette-item'
import { HighlightedText } from '#components/highlighted-text'
import { SessionRow } from '#components/session-row'
import { useLongPress } from '#components/use-long-press'
import type { SearchHit } from '#palette-search'

type CommandPaletteResultsProps = {
  groups: readonly PaletteGroup[]
  // What the search matched in each row, by item ID.
  hits?: ReadonlyMap<string, readonly SearchHit[]> | undefined
  activeIndex?: number
  onHover: (index: number) => void
  onSelect: (item: PaletteItem) => void
  onLongPress?: ((item: PaletteItem) => void) | undefined
}

const NO_HITS: readonly SearchHit[] = []

// Memoized so that moving the selection does not search the rows' text again.
const PaletteItemText = memo(function PaletteItemText({
  item,
  hits,
}: {
  item: Exclude<PaletteItem, { type: 'session' }>
  hits: readonly SearchHit[]
}) {
  const { title, subtitle } = itemMarkedText(item, hits)
  return (
    <>
      <span className="command-palette-status" aria-hidden="true">
        {itemIcon(item)}
      </span>
      <span className="command-palette-item-main">
        <span className="command-palette-item-heading">
          <strong>
            <HighlightedText marked={title} />
          </strong>
        </span>
        {subtitle.text.length > 0 ? (
          <span className="command-palette-item-subtitle">
            <HighlightedText marked={subtitle} />
          </span>
        ) : null}
      </span>
    </>
  )
})

export function CommandPaletteResults({
  groups,
  hits,
  activeIndex = 0,
  onHover,
  onSelect,
  onLongPress,
}: CommandPaletteResultsProps) {
  const longPress = useLongPress(onLongPress)
  if (groups.length === 0) {
    return <p className="command-palette-empty">No results found</p>
  }
  const items = groups.flatMap((group) => group.items)
  return groups.map((group) => (
    <section className="command-palette-group" key={group.heading}>
      <h2>{group.heading}</h2>
      {group.items.map((item) => {
        const index = items.indexOf(item)
        const active = index === activeIndex
        const itemHits = hits?.get(item.id) ?? NO_HITS
        return (
          <button
            key={item.id}
            aria-selected={active}
            className={`command-palette-item${item.type === 'session' ? ' session-row' : ''}`}
            data-palette-active={active ? 'true' : 'false'}
            data-long-press={onLongPress === undefined ? undefined : ''}
            data-tone={itemColor(item)}
            {...longPress.handlers(item)}
            onClick={() => {
              if (!longPress.consumeClick()) onSelect(item)
            }}
            onMouseMove={() => {
              onHover(index)
            }}
            role="option"
            type="button"
          >
            {item.type === 'session' ? (
              <SessionRow
                session={item.session}
                density="compact"
                hits={itemHits}
              />
            ) : (
              <PaletteItemText item={item} hits={itemHits} />
            )}
          </button>
        )
      })}
    </section>
  ))
}
