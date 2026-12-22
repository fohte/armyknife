import { createContext, type ReactNode, useContext } from 'react'

import { ItemLink } from '#components/item-link'
import {
  isRepeatedReferenceUrl,
  type Reference,
  referenceFromUrl,
  remarkLinkReferences,
  splitReferences,
} from '#components/markdown-references'
import { useMarkdownSessionLinks } from '#components/markdown-session-links'
import { SessionLink } from '#components/session-link'
import type { SyntaxCodeBlockLink } from '#components/syntax-code-block'

// A document (a draft under review, an attached file) is shown as it is, so no
// title takes the place of a reference in it.
export const ReferencesAsWritten = createContext(false)

export function useReferenceLinks() {
  const {
    sessionIds,
    taskNumbers,
    githubReferences,
    onSelectSession,
    isMobile,
  } = useMarkdownSessionLinks()
  const asWritten = useContext(ReferencesAsWritten)
  const scope = { sessionIds, taskNumbers, githubReferences }

  const renderReference = (
    reference: Reference,
    children: ReactNode,
    {
      key,
      titled,
      repeated,
    }: { key?: string; titled?: boolean; repeated?: boolean },
  ) =>
    reference.kind === 'session' ? (
      <SessionLink
        key={key}
        onSelectSession={onSelectSession}
        sessionId={reference.sessionId}
        sheet={isMobile}
        titled={titled}
      >
        {children}
      </SessionLink>
    ) : (
      <ItemLink
        key={key}
        reference={reference}
        // A task or GitHub item has its title on the first mention only.
        display={
          titled !== true ? 'written' : repeated === true ? 'number' : 'title'
        }
        sheet={isMobile}
      >
        {children}
      </ItemLink>
    )

  // Code keeps its characters, so references in it get no icon or title.
  const renderParts = (code: string): ReactNode[] =>
    splitReferences(code, scope).map((part, index) =>
      part.reference === null
        ? part.text
        : renderReference(part.reference, part.text, { key: String(index) }),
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
                renderReference(reference, children, { key: String(index) }),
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
        : renderReference(reference, children, {
            titled: !asWritten,
            repeated: isRepeatedReferenceUrl(href),
          })
    },
  }
}
