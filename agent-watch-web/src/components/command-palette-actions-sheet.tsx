import '#components/command-palette-actions-sheet.css'

import type { PaletteItem } from '#command-palette-model'
import {
  getPaletteActionState,
  type PaletteAction,
} from '#components/command-palette-actions'
import { itemResultTitle } from '#components/command-palette-item'
import { MobileSheet } from '#components/mobile-sheet'
import type { useCopySessionId } from '#components/use-copy-session-id'

type CommandPaletteActionsSheetProps = {
  item: PaletteItem
  actions: readonly PaletteAction[]
  pendingFocusSessionId?: string | null
  copyStatus: ReturnType<typeof useCopySessionId>['status']
  onSelect: (action: PaletteAction) => void
  onCancel: () => void
}

const SHEET_LABELS: Record<PaletteItem['type'], string> = {
  session: 'Session actions',
  task: 'Task actions',
  project: 'Project actions',
  command: 'Command actions',
}

export function CommandPaletteActionsSheet({
  item,
  actions,
  pendingFocusSessionId = null,
  copyStatus,
  onSelect,
  onCancel,
}: CommandPaletteActionsSheetProps) {
  const label = SHEET_LABELS[item.type]
  return (
    // The palette closes on a mousedown that reaches its overlay.
    <div
      onMouseDown={(event) => {
        event.stopPropagation()
      }}
    >
      <MobileSheet
        className="command-palette-actions-sheet"
        // A focused button would show a ring, as the focus comes from the input.
        focusContainer
        label={label}
        onClose={onCancel}
      >
        <div className="command-palette-actions-sheet-target">
          {itemResultTitle(item)}
        </div>
        <div
          aria-label={label}
          className="command-palette-actions-sheet-menu"
          role="menu"
        >
          {actions.map((action) => {
            const state = getPaletteActionState(
              action,
              item,
              pendingFocusSessionId,
              copyStatus,
            )
            return (
              <button
                key={action.id}
                aria-busy={state.busy}
                disabled={state.busy}
                onClick={() => {
                  onSelect(action)
                }}
                role="menuitem"
                type="button"
              >
                {state.label}
              </button>
            )
          })}
        </div>
        <div className="command-palette-actions-sheet-cancel">
          <button onClick={onCancel} type="button">
            Cancel
          </button>
        </div>
      </MobileSheet>
    </div>
  )
}
