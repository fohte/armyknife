export function hasValidOptionalFileNames(
  value: Record<string, unknown>,
): boolean {
  const files = value['files']
  return (
    files === undefined ||
    (Array.isArray(files) && files.every((name) => typeof name === 'string'))
  )
}

export function hasValidOptionalTodoResolution(
  value: Record<string, unknown>,
): boolean {
  const todo = value['todo']
  if (todo === undefined) return true
  return (
    typeof todo === 'object' &&
    todo !== null &&
    'seq' in todo &&
    typeof todo.seq === 'number' &&
    'title' in todo &&
    typeof todo.title === 'string' &&
    'resolution' in todo &&
    (todo.resolution === 'completed' || todo.resolution === 'rejected') &&
    'comment' in todo &&
    (todo.comment === null || typeof todo.comment === 'string')
  )
}
