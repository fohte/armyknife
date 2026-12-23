import '#components/file-card-body.css'

import { type LineRange, linesAround, splitFileLines } from '#file-reference'

const MAX_LINES = 7

// The referenced lines and the ones around them, as far as a card has room.
export function FileCardBody({
  content,
  lines,
}: {
  content: string
  lines: LineRange | null
}) {
  const fileLines = splitFileLines(content)
  const shown = linesAround(fileLines.length, lines, 2)
  return (
    <div className="file-card-code">
      {fileLines
        .slice(shown.start - 1, shown.end)
        .slice(0, MAX_LINES)
        .map((text, index) => {
          const number = shown.start + index
          const referenced =
            lines !== null && number >= lines.start && number <= lines.end
          return (
            <div key={number} data-referenced={referenced ? 'true' : undefined}>
              <span>{number}</span>
              <span>{text}</span>
            </div>
          )
        })}
    </div>
  )
}
