import '#components/markdown-message.css'

import ReactMarkdown, { type Components } from 'react-markdown'
import remarkGfm from 'remark-gfm'

import {
  remarkHtmlBreaks,
  remarkInlineOnly,
  remarkTrimNonAsciiAutolinks,
} from '#components/markdown-inline-plugins'
import {
  findCardKeys,
  findGithubReferences,
  findSessionIds,
  findTaskNumbers,
  referenceFromUrl,
  remarkLinkReferences,
} from '#components/markdown-references'
import { shortSessionId } from '#components/session-reference-state'

// Only the text of a link: the title sits inside a link or card of its own.
const components: Components = {
  p: ({ children }) => <>{children}</>,
  a: ({ href, children }) => {
    const reference = referenceFromUrl(href, {
      sessionIds: new Set(findSessionIds(href ?? '')),
    })
    return reference?.kind === 'session'
      ? shortSessionId(reference.sessionId)
      : children
  },
}

// The title of a proposal or to-do, as a link to it and its card show it. The
// references in it are read from the characters alone and never looked up, so
// that titles naming each other do not expand without end.
export function ReferenceTitle({
  children,
  writerId,
}: {
  children: string
  // The session whose proposal or to-do this titles.
  writerId?: string | undefined
}) {
  const scope = {
    writerId,
    sessionIds: new Set(findSessionIds(children)),
    taskNumbers: new Set(findTaskNumbers(children)),
    githubReferences: new Set(
      findGithubReferences(children).map((text) => text.toLowerCase()),
    ),
    // Takes a card reference out of inline code, and keeps the session ID of
    // `<session-id>/proposal-4` in full.
    cardKeys: new Set(findCardKeys(children, writerId ?? null)),
  }
  return (
    <span className="markdown-message markdown-title">
      <ReactMarkdown
        components={components}
        remarkPlugins={[
          remarkGfm,
          remarkInlineOnly,
          remarkHtmlBreaks,
          remarkTrimNonAsciiAutolinks,
          () => remarkLinkReferences(scope),
        ]}
      >
        {children}
      </ReactMarkdown>
    </span>
  )
}
