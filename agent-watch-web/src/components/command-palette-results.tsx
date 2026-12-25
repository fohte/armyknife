import type { PaletteGroup, PaletteItem } from '#command-palette-model'
import {
  itemColor,
  itemIcon,
  itemResultTitle,
  itemSubtitle,
} from '#components/command-palette-item'
import { SessionRow } from '#components/session-row'
import { useLongPress } from '#components/use-long-press'

type CommandPaletteResultsProps = {
  groups: readonly PaletteGroup[]
  activeIndex?: number
  onHover: (index: number) => void
  onSelect: (item: PaletteItem) => void
  onLongPress?: ((item: PaletteItem) => void) | undefined
}

export function CommandPaletteResults({
  groups,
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
              <SessionRow session={item.session} density="compact" />
            ) : (
              <>
                <span className="command-palette-status" aria-hidden="true">
                  {itemIcon(item)}
                </span>
                <span className="command-palette-item-main">
                  <span className="command-palette-item-heading">
                    <strong>{itemResultTitle(item)}</strong>
                  </span>
                  {itemSubtitle(item).length > 0 ? (
                    <span className="command-palette-item-subtitle">
                      {itemSubtitle(item)}
                    </span>
                  ) : null}
                </span>
              </>
            )}
          </button>
        )
      })}
    </section>
  ))
}
