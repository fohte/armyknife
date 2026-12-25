// The URLs that stand for something a bare reference also names.
import { cardKey, cardMessageId, parseCardMessageId } from '#card-references'

export const sessionIdSource =
  '[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}'
const wholeSessionIdPattern = new RegExp(`^${sessionIdSource}$`, 'i')

export const toTaskNumber = (digits: string) => String(Number(digits))

// The URL of an issue, pull request or task itself, with no fragment, query or
// sub-page.
const urlEnd = String.raw`(?![\w/?#-])`
const githubUrlSource = String.raw`https://github\.com/([a-z0-9][a-z0-9-]*)/([\w.-]+)/(?:issues|pull)/([1-9]\d{0,8})${urlEnd}`
const githubUrlPattern = new RegExp(githubUrlSource, 'gi')
const wholeGithubUrlPattern = new RegExp(`^${githubUrlSource}$`, 'i')
const taskUrlSource = String.raw`https://tq\.fohte\.net/tasks/(\d{1,9})${urlEnd}`
const taskUrlPattern = new RegExp(taskUrlSource, 'gi')
const wholeTaskUrlPattern = new RegExp(`^${taskUrlSource}$`, 'i')
// Only what tq accepts: one malformed ID fails the lookup of all of them.
const taskIdSource =
  '[0-9a-f]{8}-[0-9a-f]{4}-[1-8][0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}'
const taskIdUrlSource = String.raw`https://tq\.fohte\.net/tasks/(${taskIdSource})${urlEnd}`
const taskIdUrlPattern = new RegExp(taskIdUrlSource, 'gi')
const wholeTaskIdUrlPattern = new RegExp(`^${taskIdUrlSource}$`, 'i')

// The `owner/repo#number` of the URL of an issue or pull request, which may
// point at a comment in it.
export function githubReferenceOfUrl(url: string): string | undefined {
  const [, owner, repo, number] =
    url.split('#')[0]?.match(wholeGithubUrlPattern) ?? []
  return owner === undefined || repo === undefined || number === undefined
    ? undefined
    : `${owner}/${repo}#${number}`
}

export function findGithubUrlReferences(value: string): string[] {
  return Array.from(
    value.matchAll(githubUrlPattern),
    ([, owner = '', repo = '', number = '']) => `${owner}/${repo}#${number}`,
  )
}

export function findTaskUrlNumbers(value: string): string[] {
  return Array.from(value.matchAll(taskUrlPattern), ([, digits = '']) =>
    toTaskNumber(digits),
  )
}

export function findTaskUrlIds(value: string): string[] {
  return Array.from(value.matchAll(taskIdUrlPattern), ([, id = '']) =>
    id.toLowerCase(),
  )
}

// The numbers of tasks, keyed by their lowercased UUIDs.
export type TasksById = ReadonlyMap<string, { number: number }>

// What a watch-web query points at, or null if it is anything but a session, or
// a proposal or to-do in one.
function parseWatchWebQuery(query: URLSearchParams) {
  const sessionId = query.get('session')
  const messageId = query.get('message')
  const card = messageId === null ? null : parseCardMessageId(messageId)
  const screen = query.get('screen')
  const names = Array.from(query.keys())
  if (
    sessionId === null ||
    !wholeSessionIdPattern.test(sessionId) ||
    // Any other message is one place in a conversation.
    (messageId !== null && card === null) ||
    (screen !== null && screen !== 'conversation') ||
    new Set(names).size !== names.length ||
    names.some((name) => !['session', 'screen', 'message'].includes(name))
  ) {
    return null
  }
  return { sessionId, card }
}

// The card keys of the watch-web URLs in a text, of whatever origin, as looking
// up one too many does no harm.
export function findCardUrlKeys(value: string): string[] {
  return Array.from(value.matchAll(/\?([\w=&-]+)/g)).flatMap(([, query]) => {
    const target = parseWatchWebQuery(new URLSearchParams(query))
    if (target === null || target.card === null) return []
    const { type, seq } = target.card
    return [cardKey(target.sessionId.toLowerCase(), type, seq)]
  })
}

function watchWebTarget(url: string) {
  // Outside a browser there is no origin to compare with.
  // An empty URL would resolve to the page being shown, query and all.
  if (typeof window === 'undefined' || url === '' || url.includes('#')) {
    return null
  }
  const current = new URL(window.location.href)
  if (!URL.canParse(url, current)) return null
  const target = new URL(url, current)
  return target.origin === current.origin &&
    target.pathname === current.pathname
    ? parseWatchWebQuery(target.searchParams)
    : null
}

// The bare reference that a URL stands for in a text by `writerId`, and the
// patterns of the words with which a link label names it and says nothing more.
export function referenceOfUrl(
  url: string,
  writerId: string | null | undefined,
  tasksById?: TasksById,
): { text: string; names: string[] } | null {
  const [, owner, repo, number] = url.match(wholeGithubUrlPattern) ?? []
  if (owner !== undefined && repo !== undefined && number !== undefined) {
    return {
      text: `${owner}/${repo}#${number}`,
      names: [
        owner,
        repo.replaceAll('.', String.raw`\.`),
        String.raw`#?${number}(?!\d)`,
        String.raw`pull\s+request`,
        'pr',
        'issue',
        '/',
      ],
    }
  }

  const [, digits] = url.match(wholeTaskUrlPattern) ?? []
  const [, taskId] = url.match(wholeTaskIdUrlPattern) ?? []
  const taskNumber =
    digits ?? tasksById?.get(taskId?.toLowerCase() ?? '')?.number
  if (taskNumber !== undefined) {
    const task = toTaskNumber(String(taskNumber))
    return {
      text: `tq-${task}`,
      names: [String.raw`(?:tq-|#)?0*${task}(?!\d)`, 'tq', 'task', 'タスク'],
    }
  }

  const target = watchWebTarget(url)
  if (target === null) return null
  const { sessionId, card } = target
  const sessionNames = [
    sessionId,
    sessionId.slice(0, 8),
    'session',
    'セッション',
  ]
  if (card === null) return { text: sessionId, names: sessionNames }
  const id = cardMessageId(card.type, card.seq)
  return {
    // The writer's own card goes without the session ID, as it is written bare.
    text: sessionId.toLowerCase() === writerId ? id : `${sessionId}/${id}`,
    names: [
      ...sessionNames,
      id,
      String.raw`#?${String(card.seq)}(?!\d)`,
      ...(card.type === 'proposal' ? ['proposal'] : ['todo', 'to-do']),
      '/',
    ],
  }
}
