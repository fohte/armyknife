import { cardKey, type CardType } from '#card-references'
import type {
  MarkdownNode,
  MarkdownRoot,
} from '#components/markdown-message-types'

export type Reference =
  | { kind: 'session'; sessionId: string }
  // `number` drops the leading zeros that `text` may have.
  | { kind: 'task'; text: string; number: string }
  | { kind: 'github'; text: string }
  // A proposal or to-do. `sessionId` is the session that has it, written before
  // it or, without one, the session that wrote the text.
  | {
      kind: 'card'
      text: string
      sessionId: string
      type: CardType
      seq: number
    }

type ReferenceScope = {
  sessionIds: ReadonlySet<string>
  // The task numbers and lowercased GitHub references that become links.
  taskNumbers?: ReadonlySet<string> | undefined
  githubReferences?: ReadonlySet<string> | undefined
  // The keys of the proposals and to-dos that become links.
  cardKeys?: ReadonlySet<string> | undefined
  // The session that wrote the text. Null when unknown.
  writerId?: string | null | undefined
  // For a document, whose links and inline code keep their characters.
  asWritten?: boolean | undefined
}

type ReferenceTextPart = { reference: Reference | null; text: string }

type ReferenceMatch = { reference: Reference; start: number; text: string }

const referenceUrlPrefix = 'https://watch-reference.invalid/'
// For a task, GitHub item or card that the message has mentioned before.
const repeatedReferenceUrlPrefix = `${referenceUrlPrefix}!`

const sessionIdPattern =
  /[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/gi

// The rule tq itself uses: not within a longer word, a path or a URL.
const taskPattern = /(?<![\w/-])tq-(?<!:\/\/[!-~]*)(\d{1,9})(?![\w-])/gi

// `proposal-<number>` or `todo-<number>` in lowercase, optionally after
// `<session-id>/`, within the boundaries of a task.
const cardPattern =
  /(?<![\w/-])(?:([\da-fA-F]{8}-[\da-fA-F]{4}-[\da-fA-F]{4}-[\da-fA-F]{4}-[\da-fA-F]{12})\/)?(proposal|todo)-(?<!:\/\/[!-~]*)([1-9]\d{0,8})(?![\w-])/g

// `<owner>/<repo>#<number>`, not within a longer path or a URL.
const githubPattern =
  /(?<![\w./-])[a-z0-9][a-z0-9-]*\/[\w.-]+#(?<!:\/\/[!-~]*)[1-9]\d{0,8}(?![\w-])/gi

// The URL of an issue or pull request itself, with no fragment, query or
// sub-page.
const githubUrlSource = String.raw`https://github\.com/([a-z0-9][a-z0-9-]*)/([\w.-]+)/(?:issues|pull)/([1-9]\d{0,8})(?![\w/?#-])`
const githubUrlPattern = new RegExp(githubUrlSource, 'gi')
const wholeGithubUrlPattern = new RegExp(`^${githubUrlSource}$`, 'i')

// The `owner/repo#number` of the URL of an issue or pull request, which may
// point at a comment in it.
export function githubReferenceOfUrl(url: string): string | undefined {
  const [, owner, repo, number] =
    url.split('#')[0]?.match(wholeGithubUrlPattern) ?? []
  return owner === undefined || repo === undefined || number === undefined
    ? undefined
    : `${owner}/${repo}#${number}`
}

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
  return [
    ...Array.from(value.matchAll(githubPattern), ([text]) => text),
    ...Array.from(
      value.matchAll(githubUrlPattern),
      ([, owner = '', repo = '', number = '']) => `${owner}/${repo}#${number}`,
    ),
  ]
}

function cardsIn(value: string, writerId: string | null | undefined) {
  return Array.from(value.matchAll(cardPattern)).flatMap((match) => {
    const [text, qualifier, kind, digits] = match
    const sessionId = qualifier?.toLowerCase() ?? writerId
    if (sessionId === null || sessionId === undefined) return []
    const type: CardType = kind === 'proposal' ? 'proposal' : 'todo'
    const seq = Number(digits)
    return [
      {
        reference: { kind: 'card' as const, text, sessionId, type, seq },
        key: cardKey(sessionId, type, seq),
        start: match.index,
        text,
      },
    ]
  })
}

export function findCardKeys(value: string, writerId: string | null): string[] {
  return cardsIn(value, writerId).map(({ key }) => key)
}

// The key of the card that a message starts with.
export function leadingCardKey(
  value: string,
  writerId: string | null,
): string | null {
  const [card] = cardsIn(value, writerId)
  return card?.start === 0 ? card.key : null
}

// Drops the title written after a leading card reference, whose link shows it.
export function withoutRepeatedTitle(value: string, title: string): string {
  const [card] = value.matchAll(cardPattern)
  if (card?.index !== 0) return value
  const rest = value.slice(card[0].length)
  const written = ` ${title}`
  const after = rest.slice(written.length)
  return rest.startsWith(written) && /^(?:[:\s]|$)/.test(after)
    ? `${card[0]}${after}`
    : value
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

function matchCards(
  value: string,
  { cardKeys, writerId }: ReferenceScope,
): ReferenceMatch[] {
  return cardsIn(value, writerId).filter(
    ({ key }) => cardKeys?.has(key) === true,
  )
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
    ...matchCards(value, scope),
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

// What two mentions of the same thing share.
function mentionKey(
  reference: Exclude<Reference, { kind: 'session' }>,
): string {
  if (reference.kind === 'task') return `tq-${reference.number}`
  if (reference.kind === 'github') return reference.text.toLowerCase()
  return cardKey(reference.sessionId, reference.type, reference.seq)
}

// The text of a link label, or null if it has something else, such as an image.
function labelText(nodes: readonly MarkdownNode[]): string | null {
  let text = ''
  for (const node of nodes) {
    const part = ['text', 'inlineCode'].includes(node.type)
      ? (node.value ?? '')
      : ['emphasis', 'strong', 'delete'].includes(node.type)
        ? labelText(node.children ?? [])
        : null
    if (part === null) return null
    text += part
  }
  return text
}

// Whether a label says no more than which issue or pull request it is.
function onlyNames(
  label: string,
  owner: string,
  repo: string,
  number: string,
): boolean {
  const name = repo.replaceAll('.', String.raw`\.`)
  return new RegExp(
    String.raw`^(?:${owner}|${name}|#?${number}(?!\d)|pull\s+request|pr|issue|の|[()（）/\s])*$`,
    'i',
  ).test(label)
}

function hasImage(node: MarkdownNode): boolean {
  return (
    node.type === 'image' ||
    node.type === 'imageReference' ||
    (node.children?.some(hasImage) ?? false)
  )
}

// Keeps references and file paths in the code of a label from becoming links.
function keepCodePlain(node: MarkdownNode) {
  if (node.type === 'inlineCode') {
    node.data = { hProperties: { 'data-plain': true } }
  }
  node.children?.forEach(keepCodePlain)
}

// A link node can only carry a URL, so the matched text travels in it and is
// matched again when the anchor renders.
export function remarkLinkReferences(scope: ReferenceScope) {
  return (tree: MarkdownRoot) => {
    const mentioned = new Set<string>()
    const urlFor = (reference: Reference, text: string) => {
      // A session is shown by its title, so every mention of it has one.
      if (reference.kind === 'session') return `${referenceUrlPrefix}${text}`
      const key = mentionKey(reference)
      const prefix = mentioned.has(key)
        ? repeatedReferenceUrlPrefix
        : referenceUrlPrefix
      mentioned.add(key)
      return `${prefix}${text}`
    }

    const referenceLink = (
      reference: Reference,
      text: string,
    ): MarkdownNode => ({
      type: 'link',
      url: urlFor(reference, text),
      children: [{ type: 'text', value: text }],
    })

    // What takes the place of a link to an issue or pull request. Null for a
    // link that stays as it is.
    const replaceLink = (node: MarkdownNode): MarkdownNode[] | null => {
      const [, owner, repo, number] =
        node.url?.match(wholeGithubUrlPattern) ?? []
      if (owner === undefined || repo === undefined || number === undefined) {
        return null
      }
      const text = `${owner}/${repo}#${number}`
      if (scope.githubReferences?.has(text.toLowerCase()) !== true) return null
      const reference: Reference = { kind: 'github', text }
      const children = node.children ?? []

      if (scope.asWritten === true) {
        // An image has its own click, which a card cannot share.
        if (hasImage(node)) return null
        keepCodePlain(node)
        return [{ ...node, url: urlFor(reference, text) }]
      }

      const label = labelText(children)
      if (
        label !== null &&
        (label === node.url || onlyNames(label, owner, repo, number))
      ) {
        return [referenceLink(reference, text)]
      }
      children.forEach(keepCodePlain)
      return [
        ...children,
        { type: 'text', value: ' ' },
        referenceLink(reference, text),
      ]
    }

    // For inline code that is a GitHub reference and nothing else.
    const replaceCode = ({ value = '' }: MarkdownNode) => {
      if (scope.asWritten === true) return null
      const [part] = splitReferences(value, scope)
      return part?.reference?.kind === 'github' && part.text === value
        ? [referenceLink(part.reference, value)]
        : null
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
          const replaced =
            child.type === 'link'
              ? replaceLink(child)
              : child.type === 'inlineCode'
                ? replaceCode(child)
                : null
          if (replaced !== null) {
            nextChildren.push(...replaced)
            continue
          }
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
              : referenceLink(part.reference, part.text),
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
