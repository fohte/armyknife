export type LineRange = { start: number; end: number }

// A file that a message names as `path`, `path:line` or `path:line-line`.
export type FileReference = {
  // The reference as written.
  text: string
  path: string
  lines: LineRange | null
}

const referencePattern = /^([^\s:]+)(?::(\d+)(?:-(\d+))?)?$/

export function parseFileReference(text: string): FileReference | null {
  const match = referencePattern.exec(text)
  if (match === null) return null
  const [, path = '', start, end = start] = match
  if (/^[/~]/.test(path) || path.split('/').includes('..')) return null
  if (start === undefined) return { text, path, lines: null }
  const lines = { start: Number(start), end: Number(end) }
  return lines.start >= 1 && lines.end >= lines.start
    ? { text, path, lines }
    : null
}

export function splitFileLines(content: string): string[] {
  const lines = content.split(/\r?\n/)
  if (lines.at(-1) === '') lines.pop()
  return lines
}

// How many lines are shown when there are no referenced lines to show around.
const FALLBACK_LINES = 7

// The lines shown around a reference, in a file of `total` lines.
export function linesAround(
  total: number,
  lines: LineRange | null,
  context: number,
): LineRange {
  if (lines === null) return { start: 1, end: Math.min(total, FALLBACK_LINES) }
  // The file has lost the referenced lines, so its end is the closest to them.
  if (lines.start > total) {
    return { start: Math.max(1, total - FALLBACK_LINES + 1), end: total }
  }
  return {
    start: Math.max(1, lines.start - context),
    end: Math.min(total, lines.end + context),
  }
}
