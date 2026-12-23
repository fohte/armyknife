export function formatCompactAge(updatedAt: string) {
  const updatedAtMs = Date.parse(updatedAt)
  if (Number.isNaN(updatedAtMs)) return null
  const elapsedMinutes = Math.max(
    0,
    Math.floor((Date.now() - updatedAtMs) / 60_000),
  )
  if (elapsedMinutes < 60) return `${String(elapsedMinutes)}m`
  const elapsedHours = Math.floor(elapsedMinutes / 60)
  if (elapsedHours < 24) return `${String(elapsedHours)}h`
  return `${String(Math.floor(elapsedHours / 24))}d`
}
