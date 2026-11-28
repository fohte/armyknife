export type NewSessionRow = 'engine' | 'worktree' | 'model' | 'effort'

export function moveNewSessionRow(
  current: { engine: 'claude' | 'codex'; row: NewSessionRow },
  direction: 'up' | 'down',
): { engine: 'claude' | 'codex'; row: NewSessionRow } {
  const rows: Array<{ engine: 'claude' | 'codex'; row: NewSessionRow }> = [
    { engine: 'claude', row: 'engine' },
    { engine: 'codex', row: 'engine' },
    { engine: current.engine, row: 'worktree' },
    { engine: current.engine, row: 'model' },
    { engine: current.engine, row: 'effort' },
  ]
  const index = rows.findIndex(
    ({ engine, row }) => engine === current.engine && row === current.row,
  )
  const nextIndex = Math.max(
    0,
    Math.min(rows.length - 1, index + (direction === 'down' ? 1 : -1)),
  )
  const next = rows[nextIndex]
  return next?.row === 'engine'
    ? next
    : { engine: current.engine, row: next?.row ?? current.row }
}

export function stepOptionValue<T>(
  values: readonly T[],
  current: T | null,
  direction: 'left' | 'right',
  defaultValue: T | null = null,
): T | null {
  const defaultIsListed = defaultValue !== null && values.includes(defaultValue)
  const options: readonly (T | null)[] = defaultIsListed
    ? values
    : [null, ...values]
  const normalizedCurrent =
    defaultIsListed && current === null ? defaultValue : current
  const index = options.indexOf(normalizedCurrent)
  const nextIndex = Math.max(
    0,
    Math.min(options.length - 1, index + (direction === 'right' ? 1 : -1)),
  )
  const next = options[nextIndex] ?? null
  return defaultIsListed && next === defaultValue ? null : next
}
