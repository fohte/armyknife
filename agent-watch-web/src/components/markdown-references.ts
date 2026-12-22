import type {
  MarkdownNode,
  MarkdownRoot,
} from '#components/markdown-message-types'

export type Reference =
  | { kind: 'session'; sessionId: string }
  // `number` drops the leading zeros that `text` may have.
  | { kind: 'task'; text: string; number: string }
  | { kind: 'github'; text: string }

type ReferenceScope = {
  sessionIds: ReadonlySet<string>
  // The task numbers and lowercased GitHub references that become links.
  taskNumbers?: ReadonlySet<string> | undefined
  githubReferences?: ReadonlySet<string> | undefined
}

type ReferenceTextPart = { reference: Reference | null; text: string }

type ReferenceMatch = { reference: Reference; start: number; text: string }

const referenceUrlPrefix = 'https://watch-reference.invalid/'
// For a task or GitHub item that the message has mentioned before.
const repeatedReferenceUrlPrefix = `${referenceUrlPrefix}!`

const sessionIdPattern =
  /[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/gi

// The rule tq itself uses: not within a longer word, a path or a URL.
const taskPattern = /(?<![\w/-])tq-(?<!:\/\/[!-~]*)(\d{1,9})(?![\w-])/gi

// `<owner>/<repo>#<number>`, not within a longer path or a URL.
const githubPattern =
  /(?<![\w./-])[a-z0-9][a-z0-9-]*\/[\w.-]+#(?<!:\/\/[!-~]*)[1-9]\d{0,8}(?![\w-])/gi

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

const toTaskNumber = (digits: string) => String(Number(digits))

export function findTaskNumbers(value: string): string[] {
  return Array.from(value.matchAll(taskPattern), ([, digits = '']) =>
    toTaskNumber(digits),
  )
}

export function findGithubReferences(value: string): string[] {
  return Array.from(value.matchAll(githubPattern), ([text]) => text)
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

function matchTasks(
  value: string,
  { taskNumbers }: ReferenceScope,
): ReferenceMatch[] {
  return Array.from(value.matchAll(taskPattern)).flatMap((match) => {
    const [text, digits = ''] = match
    const number = toTaskNumber(digits)
    if (taskNumbers?.has(number) !== true) return []
    return [
      {
        reference: { kind: 'task', text, number },
        start: match.index,
        text,
      },
    ]
  })
}

function matchGithubReferences(
  value: string,
  { githubReferences }: ReferenceScope,
): ReferenceMatch[] {
  return Array.from(value.matchAll(githubPattern)).flatMap((match) => {
    const text = match[0]
    if (githubReferences?.has(text.toLowerCase()) !== true) return []
    return [{ reference: { kind: 'github', text }, start: match.index, text }]
  })
}

// Of overlapping matches the first wins, and the longer of two that start
// together.
function matchReferences(
  value: string,
  scope: ReferenceScope,
): ReferenceMatch[] {
  let end = 0
  return [
    ...matchSessionIds(value, scope),
    ...matchTasks(value, scope),
    ...matchGithubReferences(value, scope),
  ]
    .sort((a, b) => a.start - b.start || b.text.length - a.text.length)
    .filter(({ start, text }) => {
      if (start < end) return false
      end = start + text.length
      return true
    })
}

export function splitReferences(
  value: string,
  scope: ReferenceScope,
): ReferenceTextPart[] {
  const parts: ReferenceTextPart[] = []
  let previousEnd = 0

  for (const { reference, start, text } of matchReferences(value, scope)) {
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
    const mentioned = new Set<string>()
    const urlFor = (reference: Reference, text: string) => {
      // A session is shown by its title, so every mention of it has one.
      if (reference.kind === 'session') return `${referenceUrlPrefix}${text}`
      const key =
        reference.kind === 'task'
          ? `tq-${reference.number}`
          : text.toLowerCase()
      const prefix = mentioned.has(key)
        ? repeatedReferenceUrlPrefix
        : referenceUrlPrefix
      mentioned.add(key)
      return `${prefix}${text}`
    }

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
                  url: urlFor(part.reference, part.text),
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

export function isRepeatedReferenceUrl(url: string | undefined): boolean {
  return url?.startsWith(repeatedReferenceUrlPrefix) === true
}

// undefined: not a reference URL. null: a reference URL whose target is unknown.
export function referenceFromUrl(
  url: string | undefined,
  scope: ReferenceScope,
): Reference | null | undefined {
  if (url === undefined || !url.startsWith(referenceUrlPrefix)) return undefined
  const prefix = isRepeatedReferenceUrl(url)
    ? repeatedReferenceUrlPrefix
    : referenceUrlPrefix
  const text = url.slice(prefix.length)
  const [part] = splitReferences(text, scope)
  return part?.text === text ? part.reference : null
}
