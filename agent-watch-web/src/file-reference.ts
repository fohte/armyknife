export type LineRange = { start: number; end: number }

// A file that a message names, with the lines it points at.
export type FileReference = {
  // `path`, `path:line` or `path:line-line`, however the message wrote it.
  text: string
  path: string
  lines: LineRange | null
}

const referencePattern = /^([^\s:]+)(?::(\d+)(?:-(\d+))?)?$/
// A link can have spaces in its path, and `#L12` for its lines.
const linkPattern = /^([^:?#]+)(?::(\d+)(?:-(\d+))?|#L(\d+)(?:-L(\d+))?)?$/

export function fileReference(
  path: string,
  lines: LineRange | null,
): FileReference {
  if (lines === null) return { text: path, path, lines }
  const { start, end } = lines
  const range =
    start === end ? String(start) : `${String(start)}-${String(end)}`
  return { text: `${path}:${range}`, path, lines }
}

// Null for a path that cannot be in a repository, and for impossible lines.
function readReference(
  path: string,
  start: string | undefined,
  end = start,
): FileReference | null {
  // `//` starts a URL without a scheme.
  if (/^(~|\/\/)/.test(path) || path.split('/').includes('..')) return null
  if (start === undefined) return fileReference(path, null)
  const lines = { start: Number(start), end: Number(end) }
  return lines.start >= 1 && lines.end >= lines.start
    ? fileReference(path, lines)
    : null
}

// Reads inline code.
export function parseFileReference(text: string): FileReference | null {
  const match = referencePattern.exec(text)
  if (match === null) return null
  const [, path = '', start, end] = match
  return readReference(path, start, end)
}

// Reads the destination or the label of a link.
export function parseFileLink(text: string): FileReference | null {
  const match = linkPattern.exec(text)
  if (match === null) return null
  const [, path = '', start, end, hashStart, hashEnd] = match
  return readReference(path, start ?? hashStart, end ?? hashEnd)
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
