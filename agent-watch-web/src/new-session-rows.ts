export type NewSessionRow = 'engine' | 'worktree' | 'model' | 'effort'

export function moveNewSessionRow(
  current: { engine: 'claude' | 'codex'; row: NewSessionRow },
  direction: 'up' | 'down',
): { engine: 'claude' | 'codex'; row: NewSessionRow } {
  const rows: ReadonlyArray<{
    engine: 'claude' | 'codex'
    row: NewSessionRow
  }> = [
    { engine: 'claude', row: 'engine' },
    { engine: 'codex', row: 'engine' },
    { engine: 'claude', row: 'worktree' },
    { engine: 'claude', row: 'model' },
    { engine: 'claude', row: 'effort' },
    { engine: 'codex', row: 'worktree' },
    { engine: 'codex', row: 'model' },
    { engine: 'codex', row: 'effort' },
  ]
  const index = rows.findIndex(
    ({ engine, row }) => engine === current.engine && row === current.row,
  )
  if (index === -1) return current
  const offset = direction === 'down' ? 1 : -1
  const nextIndex = (index + offset + rows.length) % rows.length
  const next = rows[nextIndex]
  return next ?? current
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
