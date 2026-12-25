import type { PaletteItem } from '#command-palette-model'

type CommandPaletteHintsProps = {
  actionsOpen?: boolean
  selectedType?: PaletteItem['type'] | undefined
  picked?: boolean
  modifierLabel: string
}

export function CommandPaletteHints({
  actionsOpen = false,
  selectedType,
  picked = false,
  modifierLabel,
}: CommandPaletteHintsProps) {
  const legend = (
    <span className="command-palette-hint-legend">
      <kbd>#</kbd> task · <kbd>@</kbd> project · <kbd>&gt;</kbd> command
    </span>
  )
  if (actionsOpen) {
    return (
      <footer className="command-palette-hints">
        <span>
          <kbd>↵</kbd> Run
        </span>
        <span>
          <kbd>←</kbd> Back
        </span>
        {picked ? null : legend}
      </footer>
    )
  }
  return (
    <footer className="command-palette-hints">
      {selectedType === undefined ? null : (
        <>
          <span>
            <kbd>↵</kbd>{' '}
            {selectedType === 'session'
              ? 'Open'
              : selectedType === 'command'
                ? 'Run'
                : 'Show sessions'}
          </span>
          {selectedType === 'session' ? (
            <span>
              <kbd>{modifierLabel}↵</kbd> Open beside
            </span>
          ) : null}
          {selectedType === 'task' ? (
            <span>
              <kbd>{modifierLabel}↵</kbd> Open in tq
            </span>
          ) : null}
          <span>
            <kbd>→</kbd> Actions
          </span>
        </>
      )}
      {picked ? (
        <span>
          <kbd>⌫</kbd> Back
        </span>
      ) : (
        <>
          <span>
            <kbd>Tab</kbd> Scope
          </span>
          {legend}
        </>
      )}
    </footer>
  )
}
