export function formatSessionLocalTime(
  value: string | undefined,
  includeSeconds = false,
) {
  if (value === undefined) return null
  const date = new Date(value)
  if (Number.isNaN(date.getTime())) return null
  const options: Intl.DateTimeFormatOptions = {
    hour: '2-digit',
    minute: '2-digit',
    hourCycle: 'h23',
  }
  if (includeSeconds) options.second = '2-digit'
  return new Intl.DateTimeFormat(undefined, options).format(date)
}
