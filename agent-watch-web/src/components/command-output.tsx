import '#components/command-output.css'

import { useCallback, useLayoutEffect, useRef } from 'react'

import { keepFocusOnRemoval } from '#components/keep-focus-on-removal'

/** What a running command has printed, kept at its end unless scrolled up. */
export function CommandOutput({ output }: { output: string }) {
  const ref = useRef<HTMLPreElement>(null)
  const following = useRef(true)
  const attach = useCallback((element: HTMLPreElement | null) => {
    ref.current = element
    return keepFocusOnRemoval(element)
  }, [])

  useLayoutEffect(() => {
    const element = ref.current
    if (element !== null && following.current) {
      element.scrollTop = element.scrollHeight
    }
  }, [output])

  return (
    <pre
      ref={attach}
      className="command-output"
      aria-label="Output"
      // So that it can be scrolled with the keyboard.
      tabIndex={0}
      onScroll={(event) => {
        const { scrollHeight, scrollTop, clientHeight } = event.currentTarget
        // Scroll positions are fractional on a zoomed page.
        following.current = scrollHeight - scrollTop - clientHeight <= 1
      }}
    >
      {output}
    </pre>
  )
}
