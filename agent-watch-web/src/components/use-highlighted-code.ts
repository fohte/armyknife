import { useEffect, useState } from 'react'
import type { TokensResult } from 'shiki/types'

// The tokens of `code` once they are ready, or null while the code is shown as
// plain text. The highlighter is only loaded once highlighting is enabled.
export function useHighlightedCode(
  code: string,
  language: string,
  enabled: boolean,
): TokensResult | null {
  const [highlighted, setHighlighted] = useState<{
    code: string
    language: string
    result: TokensResult
  } | null>(null)

  useEffect(() => {
    if (!enabled) return

    let active = true
    void import('./syntax-highlighter')
      .then(({ highlightCode }) => highlightCode(code, language))
      .then((result) => {
        if (active && result !== null) {
          setHighlighted({ code, language, result })
        }
      })
      .catch((error: unknown) => {
        if (active) {
          console.error(
            'Syntax highlighting failed; showing plain text.',
            error,
          )
        }
      })

    return () => {
      active = false
    }
  }, [code, language, enabled])

  return highlighted?.code === code && highlighted.language === language
    ? highlighted.result
    : null
}
