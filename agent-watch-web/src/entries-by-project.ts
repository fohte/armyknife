// Projects keep the order in which they first appear.
export function entriesByProject<T>(
  values: readonly T[],
  projectOf: (value: T) => string,
) {
  const projects = new Map<string, T[]>()
  for (const value of values) {
    const projectValues = projects.get(projectOf(value)) ?? []
    projectValues.push(value)
    projects.set(projectOf(value), projectValues)
  }
  return Array.from(projects)
}
