import '#components/highlighted-text.css'

import { type Marked, markedSegments } from '#search-highlight'

export function HighlightedText({ marked }: { marked: Marked }) {
  return markedSegments(marked).map(({ start, text, isMatch }) =>
    isMatch ? (
      <mark className="search-match" key={start}>
        {text}
      </mark>
    ) : (
      text
    ),
  )
}
