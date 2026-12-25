import type { PaletteItem } from '#command-palette-model'
import type { PaletteAction } from '#components/command-palette-actions'
import { itemTitle } from '#components/command-palette-item'
import type { useCopySessionId } from '#components/use-copy-session-id'

type CommandPaletteActionsMenuProps = {
  item: PaletteItem
  actions: readonly PaletteAction[]
  activeIndex: number
  pendingFocusSessionId?: string | null
  copyStatus: ReturnType<typeof useCopySessionId>['status']
  onHover: (index: number) => void
  onSelect: (action: PaletteAction) => void
}

export function CommandPaletteActionsMenu({
  item,
  actions,
  activeIndex,
  pendingFocusSessionId = null,
  copyStatus,
  onHover,
  onSelect,
}: CommandPaletteActionsMenuProps) {
  return (
    <section
      aria-label={`${itemTitle(item)} actions`}
      className="command-palette-group"
      role="menu"
    >
      <h2>{itemTitle(item)}</h2>
      {actions.map((action, index) => {
        const openingTerminal =
          action.id === 'terminal' &&
          item.type === 'session' &&
          pendingFocusSessionId === item.session.id
        return (
          <div
            key={action.id}
            aria-current={index === activeIndex ? 'true' : undefined}
            className={`command-palette-action${index === activeIndex ? ' is-active' : ''}`}
            data-palette-action-active={
              index === activeIndex ? 'true' : 'false'
            }
            role="none"
            onMouseMove={() => {
              onHover(index)
            }}
          >
            <button
              role="menuitem"
              type="button"
              aria-busy={openingTerminal}
              disabled={openingTerminal}
              onClick={() => {
                onSelect(action)
              }}
            >
              {openingTerminal
                ? 'Opening terminal…'
                : action.id === 'copy'
                  ? copyStatus === 'copied'
                    ? 'Copied'
                    : copyStatus === 'failed'
                      ? 'Copy failed'
                      : 'Copy session ID'
                  : action.label}
            </button>
          </div>
        )
      })}
    </section>
  )
}
