import type {
  MarkdownNode,
  MarkdownRoot,
} from '#components/markdown-message-types'

export type Reference = { kind: 'session'; sessionId: string }

type ReferenceScope = { sessionIds: ReadonlySet<string> }

type ReferenceTextPart = { reference: Reference | null; text: string }

type ReferenceMatch = { reference: Reference; start: number; text: string }

const referenceUrlPrefix = 'https://watch-reference.invalid/'

const sessionIdPattern =
  /[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/gi

// An ID that runs on into more hex digits is part of a longer string.
function sessionIdsIn(value: string) {
  return Array.from(value.matchAll(sessionIdPattern)).filter((match) => {
    const hasHexBefore = /[0-9a-f]/i.test(value[match.index - 1] ?? '')
    const hasHexAfter = /[0-9a-f]/i.test(
      value[match.index + match[0].length] ?? '',
    )
    return !hasHexBefore && !hasHexAfter
  })
}

// Lowercased, which is how lookups and the list compare IDs.
export function findSessionIds(value: string): string[] {
  return Array.from(
    new Set(sessionIdsIn(value).map(([text]) => text.toLowerCase())),
  )
}

export function isSessionId(value: string): boolean {
  return findSessionIds(value)[0] === value.toLowerCase()
}

function matchSessionIds(
  value: string,
  { sessionIds }: ReferenceScope,
): ReferenceMatch[] {
  return sessionIdsIn(value).flatMap((match) => {
    const text = match[0]
    if (!sessionIds.has(text.toLowerCase())) return []
    return [
      {
        reference: { kind: 'session', sessionId: text },
        start: match.index,
        text,
      },
    ]
  })
}

export function splitReferences(
  value: string,
  scope: ReferenceScope,
): ReferenceTextPart[] {
  const parts: ReferenceTextPart[] = []
  let previousEnd = 0

  for (const { reference, start, text } of matchSessionIds(value, scope)) {
    if (start > previousEnd) {
      parts.push({ reference: null, text: value.slice(previousEnd, start) })
    }
    parts.push({ reference, text })
    previousEnd = start + text.length
  }

  if (previousEnd < value.length) {
    parts.push({ reference: null, text: value.slice(previousEnd) })
  }

  return parts.length > 0 ? parts : [{ reference: null, text: value }]
}

// A link node can only carry a URL, so the matched text travels in it and is
// matched again when the anchor renders.
export function remarkLinkReferences(scope: ReferenceScope) {
  return (tree: MarkdownRoot) => {
    function visit(node: MarkdownNode) {
      const children = node.children
      if (
        children === undefined ||
        node.type === 'link' ||
        node.type === 'linkReference'
      ) {
        return
      }

      const nextChildren: MarkdownNode[] = []
      for (const child of children) {
        if (child.type !== 'text' || child.value === undefined) {
          visit(child)
          nextChildren.push(child)
          continue
        }

        const parts = splitReferences(child.value, scope)
        if (!parts.some((part) => part.reference !== null)) {
          nextChildren.push(child)
          continue
        }

        for (const part of parts) {
          nextChildren.push(
            part.reference === null
              ? { type: 'text', value: part.text }
              : {
                  type: 'link',
                  url: `${referenceUrlPrefix}${part.text}`,
                  children: [{ type: 'text', value: part.text }],
                },
          )
        }
      }
      node.children = nextChildren
    }

    visit(tree)
  }
}

// undefined: not a reference URL. null: a reference URL whose target is unknown.
export function referenceFromUrl(
  url: string | undefined,
  scope: ReferenceScope,
): Reference | null | undefined {
  if (url === undefined || !url.startsWith(referenceUrlPrefix)) return undefined
  const text = url.slice(referenceUrlPrefix.length)
  const [part] = splitReferences(text, scope)
  return part?.text === text ? part.reference : null
}
