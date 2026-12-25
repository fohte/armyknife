import type { PickedPaletteItem } from '#command-palette-model'

type CommandPaletteChipProps = {
  item: PickedPaletteItem
  mobile?: boolean
  onRemove: () => void
}

export function CommandPaletteChip({
  item,
  mobile = false,
  onRemove,
}: CommandPaletteChipProps) {
  const shortName =
    item.type === 'task' ? `tq-${String(item.task.number)}` : item.name
  return (
    <span className="command-palette-chip" data-mobile={mobile}>
      <span className="command-palette-chip-label">
        {item.type === 'task' ? (
          <>
            <span className="command-palette-chip-number">{shortName}</span>{' '}
            {item.task.title}
          </>
        ) : (
          shortName
        )}
      </span>
      <button
        aria-label={`Remove ${shortName}`}
        onClick={onRemove}
        type="button"
      >
        ×
      </button>
    </span>
  )
}
