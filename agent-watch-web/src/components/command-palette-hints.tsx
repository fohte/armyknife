import type { PaletteItem } from '#command-palette-model'

type CommandPaletteHintsProps = {
  actionsOpen?: boolean
  selectedType?: PaletteItem['type'] | undefined
  picked?: boolean
  openBesideModifier: string
}

export function CommandPaletteHints({
  actionsOpen = false,
  selectedType,
  picked = false,
  openBesideModifier,
}: CommandPaletteHintsProps) {
  if (actionsOpen) {
    return (
      <footer className="command-palette-hints">
        <span>
          <kbd>↵</kbd> Select
        </span>
        <span>
          <kbd>←</kbd> Back
        </span>
        <span>
          <kbd>↑↓</kbd> Navigate
        </span>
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
              <kbd>{openBesideModifier}↵</kbd> Open beside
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
          <span className="command-palette-hint-legend">
            <kbd>#</kbd> task · <kbd>@</kbd> project · <kbd>&gt;</kbd> command
          </span>
        </>
      )}
    </footer>
  )
}
