import type { ReactNode } from 'react'

import {
  type Reference,
  referenceFromUrl,
  remarkLinkReferences,
  splitReferences,
} from '#components/markdown-references'
import { useMarkdownSessionLinks } from '#components/markdown-session-links'
import { SessionLink } from '#components/session-link'
import type { SyntaxCodeBlockLink } from '#components/syntax-code-block'

export function useReferenceLinks() {
  // Callers never assemble what a reference kind needs, so it is read here.
  const { sessionIds, onSelectSession } = useMarkdownSessionLinks()
  const scope = { sessionIds }

  const renderReference = (
    reference: Reference,
    children: ReactNode,
    key?: string,
  ) => (
    <SessionLink
      key={key}
      onSelectSession={onSelectSession}
      sessionId={reference.sessionId}
    >
      {children}
    </SessionLink>
  )

  const renderParts = (code: string): ReactNode[] =>
    splitReferences(code, scope).map((part, index) =>
      part.reference === null
        ? part.text
        : renderReference(part.reference, part.text, String(index)),
    )

  return {
    remarkReferenceLinks: () => remarkLinkReferences(scope),
    linkInlineCode: renderParts,
    linkCodeBlock: (code: string) => {
      let offset = 0
      const links = splitReferences(code, scope).flatMap(
        ({ reference, text }, index): SyntaxCodeBlockLink[] => {
          const start = offset
          offset += text.length
          if (reference === null) return []
          return [
            {
              start,
              end: offset,
              render: (children) =>
                renderReference(reference, children, String(index)),
            },
          ]
        },
      )
      return { children: <>{renderParts(code)}</>, links }
    },
    // Returns null for an ordinary link.
    renderAnchor: (href: string | undefined, children: ReactNode) => {
      const reference = referenceFromUrl(href, scope)
      if (reference === undefined) return null
      return reference === null
        ? children
        : renderReference(reference, children)
    },
  }
}
