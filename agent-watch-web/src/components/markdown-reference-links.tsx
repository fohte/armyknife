import { createContext, type ReactNode, useContext } from 'react'

import { ItemLink } from '#components/item-link'
import {
  isRepeatedReferenceUrl,
  leadingCardKey,
  type Reference,
  referenceFromUrl,
  remarkLinkReferences,
  splitReferences,
  withoutRepeatedTitle,
} from '#components/markdown-references'
import { useMarkdownSessionLinks } from '#components/markdown-session-links'
import { SessionLink } from '#components/session-link'
import type { SyntaxCodeBlockLink } from '#components/syntax-code-block'
import { useReference } from '#reference-store'
import { ReferencedItemsContext } from '#referenced-items'

// A document (a draft under review, an attached file) is shown as it is, so no
// title takes the place of a reference in it.
export const ReferencesAsWritten = createContext(false)

// The session that wrote the text being shown, whose proposals and to-dos it
// names without a session ID. Null where that is unknown.
export const ReferenceWriter = createContext<string | null>(null)

export function useReferenceWriter() {
  const writerId = useContext(ReferenceWriter)
  // No session wrote a document.
  return useContext(ReferencesAsWritten) ? null : writerId
}

// A message that starts with `proposal-4 <title>` shows the title in its link,
// so the written one is left out.
export function useWithoutLinkedTitle(source: string): string {
  const asWritten = useContext(ReferencesAsWritten)
  const writerId = useReferenceWriter()
  const items = useContext(ReferencedItemsContext)
  const card = useReference(
    items?.cards,
    asWritten ? null : leadingCardKey(source, writerId),
  )
  return card?.status === 'found'
    ? withoutRepeatedTitle(source, card.value.title)
    : source
}

export function useReferenceLinks() {
  const {
    sessionIds,
    taskNumbers,
    githubReferences,
    cardKeys,
    tasksById,
    onSelectSession,
    isMobile,
  } = useMarkdownSessionLinks()
  const asWritten = useContext(ReferencesAsWritten)
  const writerId = useReferenceWriter()
  const scope = {
    sessionIds,
    taskNumbers,
    githubReferences,
    cardKeys,
    tasksById,
    writerId,
    asWritten,
  }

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
        // A task, GitHub item or card has its title on the first mention only.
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
