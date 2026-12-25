import type { PaletteItem } from '#command-palette-model'

// `modEnter` marks the action that ⌘↵ (Ctrl+↵) runs.
export type PaletteAction = { id: string; label: string; modEnter?: boolean }

export function openTqTask(id: string) {
  window.open(
    `https://tq.fohte.net/tasks/${encodeURIComponent(id)}`,
    '_blank',
    'noopener,noreferrer',
  )
}

export function getCommandPaletteActions(
  item: PaletteItem | null,
  canRestart = false,
): PaletteAction[] {
  if (item?.type === 'session') {
    return [
      { id: 'open', label: 'Open session' },
      { id: 'open-beside', label: 'Open beside', modEnter: true },
      { id: 'later', label: 'Later' },
      { id: 'copy', label: 'Copy session ID' },
      ...(item.session.canOpenInTerminal === true
        ? [{ id: 'terminal', label: 'Open in terminal' }]
        : []),
      { id: 'close', label: 'Close this session' },
      ...(canRestart ? [{ id: 'restart', label: 'Restart session' }] : []),
      ...(canRestart
        ? [{ id: 'restart-when-idle', label: 'Restart when idle' }]
        : []),
    ]
  }
  if (item?.type === 'command') {
    return [{ id: 'command', label: 'Run command' }]
  }
  if (item === null) return []
  return [
    { id: 'destination', label: 'Show sessions' },
    ...(item.type === 'task'
      ? [{ id: 'open-tq', label: 'Open in tq', modEnter: true }]
      : []),
  ]
}
