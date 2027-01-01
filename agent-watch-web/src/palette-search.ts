// Match strength. A field's score is the strength times its weight.
const WHOLE = 3
const START = 2
const INSIDE = 1
const TYPO = 0.5

// A number counts as much as a title.
const NUMBER_WEIGHT = 8

export type SearchTerm = {
  text: string
  // `text` without separators, so that `oventimer` finds `oven_timer`.
  joined: string
  number: string | null
}

export type SearchDocument = {
  title: string
  fields: ReadonlyArray<
    readonly [weight: number, text: string | null | undefined]
  >
  numbers: readonly number[]
  ended?: boolean
  // 0 is the most recently opened.
  recentRank?: number
  // A row that Enter runs without asking, so a title that starts with the input
  // does not move its group above one with the same score.
  runsAtOnce?: boolean
  // Skips the title coverage tie-break, which would favor a shorter title.
  tiesKeepOrder?: boolean
}

function normalize(text: string) {
  return (
    text
      .normalize('NFKC')
      .toLowerCase()
      // Katakana to hiragana.
      .replace(/[\u30a1-\u30f6]/g, (char) =>
        String.fromCharCode(char.charCodeAt(0) - 0x60),
      )
      .replace(/[\s\-_/.:#,()[\]・、。「」]+/g, ' ')
      .trim()
  )
}

export function parseSearchTerms(query: string): SearchTerm[] {
  return (
    query
      .normalize('NFKC')
      // Romaji that an input method has not yet turned into kana: lowercase
      // consonants only, so that a word such as `UI` typed after kana is kept.
      .replace(/(?<=[ぁ-ゖァ-ヶ]ー?)[b-df-hj-np-tv-z]{1,2}$/, '')
      .replace(/(^|\s)tq\s+(?=\d)/gi, '$1tq-')
      .split(/\s+/)
      .flatMap((raw) => {
        const text = normalize(raw)
        if (text === '') return []
        const number = /^(?:tq[-−ー]?|#)?(\d+)$/i.exec(raw)?.[1] ?? null
        return [{ text, joined: text.replaceAll(' ', ''), number }]
      })
  )
}

function target(raw: string) {
  const text = normalize(raw)
  let joined = ''
  const starts: number[] = []
  for (const word of text.split(' ')) {
    starts.push(joined.length)
    joined += word
  }
  return { text, joined, starts, words: text.match(/[a-z0-9]+/g) ?? [] }
}

type Target = ReturnType<typeof target>

// Any position next to a non-alphanumeric character is a word boundary, which
// makes every position in Japanese text one.
function isBoundary(text: string, index: number) {
  const latin = /[a-z0-9]/
  return !latin.test(text.charAt(index - 1)) || !latin.test(text.charAt(index))
}

// Whether `term` is the start of `word` with one letter changed, added, missed or
// swapped with its neighbor. The first letter has to be right.
function isOneTypoAway(term: string, word: string) {
  if (term.charAt(0) !== word.charAt(0)) return false
  let i = 0
  while (i < term.length && term.charAt(i) === word.charAt(i)) i++
  const rest = term.slice(i)
  if (rest === '') return false
  return (
    (i < word.length && word.startsWith(rest.slice(1), i + 1)) ||
    word.startsWith(rest.slice(1), i) ||
    word.startsWith(rest, i + 1) ||
    (rest.length > 1 &&
      word.startsWith(rest.charAt(1) + rest.charAt(0) + rest.slice(2), i))
  )
}

function strength(term: SearchTerm, field: Target, typos: boolean) {
  // One or two letters are too common inside words to match there.
  const short = /^[a-z0-9]{1,2}$/.test(term.text)
  let best = 0
  for (
    let i = field.text.indexOf(term.text);
    i >= 0;
    i = field.text.indexOf(term.text, i + 1)
  ) {
    if (isBoundary(field.text, i)) {
      if (isBoundary(field.text, i + term.text.length)) return WHOLE
      best = START
    } else if (!short) {
      best = Math.max(best, INSIDE)
    }
  }
  if (best > 0) return best
  if (
    term.joined.length >= 3 &&
    field.starts.some((start) => field.joined.startsWith(term.joined, start))
  ) {
    return START
  }
  if (
    typos &&
    /^[a-z0-9]{4,}$/.test(term.joined) &&
    !/^\d+$/.test(term.joined) &&
    field.words.some((word) => isOneTypoAway(term.joined, word))
  ) {
    return TYPO
  }
  return 0
}

function numberStrength(term: SearchTerm, numbers: readonly number[]) {
  const { number } = term
  if (number === null) return 0
  if (numbers.some((candidate) => String(candidate) === number)) return WHOLE
  if (numbers.some((candidate) => String(candidate).startsWith(number))) {
    return START
  }
  return 0
}

// Null unless every term matches some field or number.
function score(
  terms: readonly SearchTerm[],
  document: SearchDocument,
  typos: boolean,
) {
  const title = target(document.title)
  const fields = document.fields.flatMap(([weight, text]) =>
    text === null || text === undefined
      ? []
      : [{ weight, value: target(text) }],
  )
  const covered = new Set<number>()
  let total = 0
  for (const term of terms) {
    const inTitle = strength(term, title, typos)
    const best = Math.max(
      numberStrength(term, document.numbers) * NUMBER_WEIGHT,
      ...fields.map(
        (field) => strength(term, field.value, typos) * field.weight,
      ),
    )
    if (best === 0) return null
    total += best
    if (inTitle === 0) continue
    for (
      let i = title.joined.indexOf(term.joined);
      i >= 0;
      i = title.joined.indexOf(term.joined, i + 1)
    ) {
      for (let at = i; at < i + term.joined.length; at++) covered.add(at)
    }
  }
  const coverage = covered.size / Math.max(1, title.joined.length)
  if (coverage === 1) total += 2
  if (title.text.includes(terms.map((term) => term.text).join(' '))) total += 1
  const leads = title.joined.startsWith(
    terms.map((term) => term.joined).join(''),
  )
  return { total, coverage, leads }
}

function rank<T>(
  items: readonly T[],
  terms: readonly SearchTerm[],
  describe: (item: T) => SearchDocument,
  typos: boolean,
) {
  return (
    items
      .flatMap((item) => {
        const document = describe(item)
        const result = score(terms, document, typos)
        return result === null
          ? []
          : [
              {
                item,
                total: result.total,
                leads: result.leads && document.runsAtOnce !== true,
                coverage: document.tiesKeepOrder === true ? 0 : result.coverage,
                ended: document.ended === true,
                recentRank: document.recentRank ?? Number.MAX_SAFE_INTEGER,
              },
            ]
      })
      // The sort is stable, so full ties keep the order of `items`.
      .sort(
        (a, b) =>
          b.total - a.total ||
          Number(a.ended) - Number(b.ended) ||
          a.recentRank - b.recentRank ||
          b.coverage - a.coverage,
      )
  )
}

function rankGroups<T>(
  groups: ReadonlyArray<readonly T[]>,
  terms: readonly SearchTerm[],
  describe: (item: T) => SearchDocument,
) {
  const exact = groups.map((items) => rank(items, terms, describe, false))
  return exact.some((hits) => hits.length > 0)
    ? exact
    : groups.map((items) => rank(items, terms, describe, true))
}

// Filters and ranks each group on its own. Typos are forgiven only when no group
// has an exact match. Without terms the groups are returned as they are.
export function searchGroups<T>(
  groups: ReadonlyArray<readonly T[]>,
  terms: readonly SearchTerm[],
  describe: (item: T) => SearchDocument,
): Array<readonly T[]> {
  if (terms.length === 0) return [...groups]
  return rankGroups(groups, terms, describe).map((hits) =>
    hits.map(({ item }) => item),
  )
}

// `searchGroups` for headed groups, listed by their first rows: by score, then a
// title that starts with the input, then the order of `groups`.
export function searchGroupsBestFirst<T>(
  groups: ReadonlyArray<{ heading: string; items: readonly T[] }>,
  terms: readonly SearchTerm[],
  describe: (item: T) => SearchDocument,
): Array<{ heading: string; items: readonly T[] }> {
  if (terms.length === 0) return [...groups]
  const ranked = rankGroups(
    groups.map((group) => group.items),
    terms,
    describe,
  )
  return groups
    .map(({ heading }, index) => ({ heading, hits: ranked[index] ?? [] }))
    .sort(
      (a, b) =>
        (b.hits[0]?.total ?? 0) - (a.hits[0]?.total ?? 0) ||
        Number(b.hits[0]?.leads === true) - Number(a.hits[0]?.leads === true),
    )
    .map(({ heading, hits }) => ({
      heading,
      items: hits.map(({ item }) => item),
    }))
}
