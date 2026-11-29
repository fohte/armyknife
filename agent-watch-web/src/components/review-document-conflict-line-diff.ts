export type ReviewDocumentConflictLine = {
  kind: 'context' | 'added' | 'removed'
  text: string
}

const MAX_LINE_DIFF_WORK = 250_000

export function diffReviewDocumentLines(
  before: string,
  after: string,
): ReviewDocumentConflictLine[] {
  const beforeLines = splitLines(before)
  const afterLines = splitLines(after)
  if (before === after) {
    return beforeLines.map((text) => ({ kind: 'context', text }))
  }

  let prefixLength = 0
  while (
    prefixLength < beforeLines.length &&
    prefixLength < afterLines.length &&
    beforeLines[prefixLength] === afterLines[prefixLength]
  ) {
    prefixLength += 1
  }
  let suffixLength = 0
  while (
    suffixLength < beforeLines.length - prefixLength &&
    suffixLength < afterLines.length - prefixLength &&
    beforeLines[beforeLines.length - suffixLength - 1] ===
      afterLines[afterLines.length - suffixLength - 1]
  ) {
    suffixLength += 1
  }

  const beforeMiddle = beforeLines.slice(
    prefixLength,
    beforeLines.length - suffixLength,
  )
  const afterMiddle = afterLines.slice(
    prefixLength,
    afterLines.length - suffixLength,
  )
  const commonLines =
    beforeMiddle.length * afterMiddle.length <= MAX_LINE_DIFF_WORK
      ? longestCommonSubsequence(beforeMiddle, afterMiddle)
      : []
  const changes: ReviewDocumentConflictLine[] = beforeLines
    .slice(0, prefixLength)
    .map((text) => ({ kind: 'context' as const, text }))
  let beforeIndex = 0
  let afterIndex = 0

  for (const commonLine of commonLines) {
    while (beforeMiddle[beforeIndex] !== commonLine) {
      changes.push({ kind: 'removed', text: beforeMiddle[beforeIndex] ?? '' })
      beforeIndex += 1
    }
    while (afterMiddle[afterIndex] !== commonLine) {
      changes.push({ kind: 'added', text: afterMiddle[afterIndex] ?? '' })
      afterIndex += 1
    }
    changes.push({ kind: 'context', text: commonLine })
    beforeIndex += 1
    afterIndex += 1
  }

  while (beforeIndex < beforeMiddle.length) {
    changes.push({ kind: 'removed', text: beforeMiddle[beforeIndex] ?? '' })
    beforeIndex += 1
  }
  while (afterIndex < afterMiddle.length) {
    changes.push({ kind: 'added', text: afterMiddle[afterIndex] ?? '' })
    afterIndex += 1
  }
  changes.push(
    ...beforeLines
      .slice(beforeLines.length - suffixLength)
      .map((text) => ({ kind: 'context' as const, text })),
  )
  return changes
}

function splitLines(value: string) {
  return value.length === 0 ? [] : value.split('\n')
}

function longestCommonSubsequence(
  left: readonly string[],
  right: readonly string[],
): string[] {
  if (left.length === 0 || right.length === 0) return []
  if (left.length === 1) {
    const line = left[0]
    return line !== undefined && right.includes(line) ? [line] : []
  }

  const midpoint = Math.floor(left.length / 2)
  const leftHalf = left.slice(0, midpoint)
  const rightHalf = left.slice(midpoint)
  const forwardLengths = commonSubsequenceLengths(leftHalf, right)
  const reverseLengths = commonSubsequenceLengths(
    [...rightHalf].reverse(),
    [...right].reverse(),
  )
  let splitAt = 0
  let longest = -1
  for (let index = 0; index <= right.length; index += 1) {
    const length =
      (forwardLengths[index] ?? 0) + (reverseLengths[right.length - index] ?? 0)
    if (length > longest) {
      longest = length
      splitAt = index
    }
  }

  return [
    ...longestCommonSubsequence(leftHalf, right.slice(0, splitAt)),
    ...longestCommonSubsequence(rightHalf, right.slice(splitAt)),
  ]
}

function commonSubsequenceLengths(
  left: readonly string[],
  right: readonly string[],
): number[] {
  let previous = Array<number>(right.length + 1).fill(0)
  for (const leftLine of left) {
    const current = Array<number>(right.length + 1).fill(0)
    for (let index = 1; index <= right.length; index += 1) {
      current[index] =
        leftLine === right[index - 1]
          ? (previous[index - 1] ?? 0) + 1
          : Math.max(previous[index] ?? 0, current[index - 1] ?? 0)
    }
    previous = current
  }
  return previous
}
