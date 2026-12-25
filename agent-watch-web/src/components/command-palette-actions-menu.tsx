import type { PaletteItem } from '#command-palette-model'
import {
  getPaletteActionState,
  type PaletteAction,
} from '#components/command-palette-actions'
import { itemResultTitle } from '#components/command-palette-item'
import type { useCopySessionId } from '#components/use-copy-session-id'

type CommandPaletteActionsMenuProps = {
  item: PaletteItem
  actions: readonly PaletteAction[]
  activeIndex: number
  modifierLabel: string
  pendingFocusSessionId?: string | null
  copyStatus: ReturnType<typeof useCopySessionId>['status']
  onHover: (index: number) => void
  onSelect: (action: PaletteAction) => void
}

export function CommandPaletteActionsMenu({
  item,
  actions,
  activeIndex,
  modifierLabel,
  pendingFocusSessionId = null,
  copyStatus,
  onHover,
  onSelect,
}: CommandPaletteActionsMenuProps) {
  const title = itemResultTitle(item)
  return (
    <div
      aria-label={`${title} actions`}
      className="command-palette-actions"
      role="menu"
    >
      <div className="command-palette-actions-target">{title}</div>
      {actions.map((action, index) => {
        const { label, busy } = getPaletteActionState(
          action,
          item,
          pendingFocusSessionId,
          copyStatus,
        )
        const key =
          index === 0
            ? '↵'
            : action.modEnter === true
              ? `${modifierLabel}↵`
              : null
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
              aria-busy={busy}
              disabled={busy}
              onClick={() => {
                onSelect(action)
              }}
            >
              {label}
              {key === null ? null : <kbd>{key}</kbd>}
            </button>
          </div>
        )
      })}
    </div>
  )
}
