import {
  matchNumber,
  matchRanges,
  type Range,
  type SearchHit,
} from '#palette-search'

// A text and its highlighted ranges, sorted and apart from each other.
export type Marked = { text: string; ranges: readonly Range[] }

function merge(ranges: readonly Range[]): Range[] {
  const merged: Array<[number, number]> = []
  for (const [start, end] of ranges.toSorted((a, b) => a[0] - b[0])) {
    const last = merged.at(-1)
    if (last !== undefined && start <= last[1]) {
      last[1] = Math.max(last[1], end)
    } else {
      merged.push([start, end])
    }
  }
  return merged
}

export function plain(text: string): Marked {
  return { text, ranges: [] }
}

export function mark(hits: readonly SearchHit[], text: string): Marked {
  return { text, ranges: merge(hits.flatMap((hit) => matchRanges(hit, text))) }
}

export function markNumber(
  hits: readonly SearchHit[],
  number: number,
  githubNumbers?: boolean,
): Marked {
  return {
    text: String(number),
    ranges: merge(
      hits.flatMap((hit) => matchNumber(hit, number, githubNumbers)),
    ),
  }
}

export function joinMarked(parts: readonly Marked[], separator = ''): Marked {
  let text = ''
  const ranges: Range[] = []
  for (const [index, part] of parts.entries()) {
    if (index > 0) text += separator
    const offset = text.length
    ranges.push(
      ...part.ranges.map(([start, end]): Range => [
        start + offset,
        end + offset,
      ]),
    )
    text += part.text
  }
  return { text, ranges }
}

export function sliceMarked(
  { text, ranges }: Marked,
  from: number,
  to = text.length,
): Marked {
  return {
    text: text.slice(from, to),
    ranges: ranges.flatMap(([start, end]): Range[] =>
      end <= from || start >= to
        ? []
        : [[Math.max(start, from) - from, Math.min(end, to) - from]],
    ),
  }
}

export function markedSegments({ text, ranges }: Marked) {
  const segments: Array<{ start: number; text: string; isMatch: boolean }> = []
  const push = (start: number, end: number, isMatch: boolean) => {
    if (end > start) {
      segments.push({ start, text: text.slice(start, end), isMatch })
    }
  }
  let at = 0
  for (const [start, end] of ranges) {
    push(at, start, false)
    push(start, end, true)
    at = end
  }
  push(at, text.length, false)
  return segments
}
