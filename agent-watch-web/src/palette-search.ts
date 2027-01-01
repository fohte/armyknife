// Match strength. A field's score is the strength times its weight.
const WHOLE = 3
const START = 2
const INSIDE = 1
const TYPO = 0.5

// A number counts as much as a title.
const NUMBER_WEIGHT = 8

export type SearchTerm = {
  // As typed, after NFKC folding and with `tq 12` joined into `tq-12`.
  raw: string
  text: string
  // `text` without separators, so that `oventimer` finds `oven_timer`.
  joined: string
  number: string | null
  // Written as `tq-12`, so it is not the number of an issue or a PR.
  tqNumber: boolean
}

export type SearchDocument = {
  title: string
  fields: ReadonlyArray<
    readonly [weight: number, text: string | null | undefined]
  >
  numbers: readonly number[]
  // Set when `numbers` are those of an issue or a PR.
  githubNumbers?: boolean
  ended?: boolean
  // 0 is the most recently opened.
  recentRank?: number
  // A row that Enter runs without asking, so its group goes below the others
  // with the same score.
  runsAtOnce?: boolean
  // Skips the title coverage tie-break, which would favor a shorter title.
  tiesKeepOrder?: boolean
}

const SEPARATORS = /[\s\-_/.:#,()[\]・、。「」]+/g

// The spellings that count as the same character.
function fold(text: string) {
  return (
    text
      .normalize('NFKC')
      .toLowerCase()
      // Katakana to hiragana.
      .replace(/[\u30a1-\u30f6]/g, (char) =>
        String.fromCharCode(char.charCodeAt(0) - 0x60),
      )
  )
}

function normalize(text: string) {
  return fold(text).replace(SEPARATORS, ' ').trim()
}

export function parseSearchTerms(query: string): SearchTerm[] {
  return (
    query
      .normalize('NFKC')
      // Romaji that an input method has not yet turned into kana: lowercase
      // consonants only, so that a word such as `UI` typed after kana is kept.
      .replace(/(?<=[ぁ-ゖァ-ヶ]ー?)[b-df-hj-np-tv-z]{1,2}$/, '')
      .replace(/(^|\s)(tq)\s+(?=\d)/gi, '$1$2-')
      .split(/\s+/)
      .flatMap((raw) => {
        const text = normalize(raw)
        if (text === '') return []
        const number = /^(?:tq[-−ー]?|#)?(\d+)$/i.exec(raw)?.[1] ?? null
        const joined = text.replaceAll(' ', '')
        return [{ raw, text, joined, number, tqNumber: /^tq/i.test(raw) }]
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

// The places where `term` is written in `field`, as ranges of `field.text`.
function* occurrences(term: SearchTerm, field: Target) {
  // One or two letters are too common inside words to match there.
  const short = /^[a-z0-9]{1,2}$/.test(term.text)
  for (
    let start = field.text.indexOf(term.text);
    start >= 0;
    start = field.text.indexOf(term.text, start + 1)
  ) {
    const end = start + term.text.length
    if (isBoundary(field.text, start)) {
      const strength = isBoundary(field.text, end) ? WHOLE : START
      yield { start, end, strength }
    } else if (!short) {
      yield { start, end, strength: INSIDE }
    }
  }
}

// The places where `term` matches from the start of a word with the separators
// left out, as ranges of `field.text`.
function* joinedOccurrences(term: SearchTerm, field: Target) {
  if (term.joined.length < 3) return
  // `field.text` has one separator before each word but the first.
  const inText = (index: number) =>
    index + field.starts.filter((start) => start <= index).length - 1
  for (const start of field.starts) {
    if (!field.joined.startsWith(term.joined, start)) continue
    yield {
      start: inText(start),
      end: inText(start + term.joined.length - 1) + 1,
    }
  }
}

function allowsTypos(term: SearchTerm) {
  return /^[a-z0-9]{4,}$/.test(term.joined) && !/^\d+$/.test(term.joined)
}

function strength(term: SearchTerm, field: Target, typos: boolean) {
  let best = 0
  for (const occurrence of occurrences(term, field)) {
    if (occurrence.strength === WHOLE) return WHOLE
    best = Math.max(best, occurrence.strength)
  }
  if (best > 0) return best
  if (joinedOccurrences(term, field).next().done !== true) return START
  if (
    typos &&
    allowsTypos(term) &&
    field.words.some((word) => isOneTypoAway(term.joined, word))
  ) {
    return TYPO
  }
  return 0
}

function numberStrength(
  term: SearchTerm,
  document: Pick<SearchDocument, 'numbers' | 'githubNumbers'>,
) {
  const { number } = term
  const { numbers } = document
  if (number === null) return 0
  if (term.tqNumber && document.githubNumbers === true) return 0
  if (numbers.some((candidate) => String(candidate) === number)) return WHOLE
  if (numbers.some((candidate) => String(candidate).startsWith(number))) {
    return START
  }
  return 0
}

function prepare(document: SearchDocument) {
  return {
    document,
    title: target(document.title),
    fields: document.fields.flatMap(([weight, text]) =>
      text === null || text === undefined
        ? []
        : [{ weight, value: target(text) }],
    ),
  }
}

type Prepared = ReturnType<typeof prepare>

// Null unless every term matches some field or number.
function score(
  terms: readonly SearchTerm[],
  { document, title, fields }: Prepared,
  typos: boolean,
) {
  const covered = new Set<number>()
  let total = 0
  for (const term of terms) {
    const inTitle = strength(term, title, typos)
    const numbered = numberStrength(term, document)
    const best = Math.max(
      numbered * NUMBER_WEIGHT,
      ...fields.map(
        (field) => strength(term, field.value, typos) * field.weight,
      ),
    )
    if (best === 0) return null
    total += best
    // Outranks the bonus of a title that only contains the number.
    if (numbered === WHOLE) total += 2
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

// Prepared once per search, which may score the same rows several times.
function prepareGroups<T>(
  groups: ReadonlyArray<readonly T[]>,
  describe: (item: T) => SearchDocument,
) {
  return groups.map((items) =>
    items.map((item) => ({ item, ...prepare(describe(item)) })),
  )
}

type Row<T> = Prepared & { item: T }

function rank<T>(
  rows: ReadonlyArray<Row<T>>,
  terms: readonly SearchTerm[],
  typos: boolean,
) {
  return (
    rows
      .flatMap((row) => {
        const { document } = row
        const result = score(terms, row, typos)
        return result === null
          ? []
          : [
              {
                row,
                total: result.total,
                coverage: document.tiesKeepOrder === true ? 0 : result.coverage,
                ended: document.ended === true,
                recentRank: document.recentRank ?? Number.MAX_SAFE_INTEGER,
              },
            ]
      })
      // The sort is stable, so full ties keep the order of `rows`.
      .sort(
        (a, b) =>
          b.total - a.total ||
          Number(a.ended) - Number(b.ended) ||
          a.recentRank - b.recentRank ||
          b.coverage - a.coverage,
      )
      .map(({ row }) => row)
  )
}

// Typos are forgiven only when no group has an exact match.
function rankGroups<T>(
  groups: ReadonlyArray<ReadonlyArray<Row<T>>>,
  terms: readonly SearchTerm[],
) {
  const exact = groups.map((rows) => rank(rows, terms, false))
  return exact.some((rows) => rows.length > 0)
    ? exact
    : groups.map((rows) => rank(rows, terms, true))
}

function itemsOf<T>(groups: ReadonlyArray<ReadonlyArray<Row<T>>>) {
  return groups.map((rows) => rows.map(({ item }) => item))
}

// Filters and ranks each group on its own, except that typos are forgiven only
// when no group has an exact match. Without terms the groups are returned as
// they are.
export function searchGroups<T>(
  groups: ReadonlyArray<readonly T[]>,
  terms: readonly SearchTerm[],
  describe: (item: T) => SearchDocument,
): Array<readonly T[]> {
  if (terms.length === 0) return [...groups]
  return itemsOf(rankGroups(prepareGroups(groups, describe), terms))
}

// `searchGroups`, except that when no row has every term, the terms that no row
// has are left out of the search and returned as `missing`, as typed. Rows that
// run at once are then left out too, so that Enter does not run one for an input
// that was only partly used. If that leaves no row, the groups are empty and so
// is `missing`. `terms` are the ones that were searched.
export function searchGroupsSkippingMissing<T>(
  groups: ReadonlyArray<readonly T[]>,
  terms: readonly SearchTerm[],
  describe: (item: T) => SearchDocument,
): {
  groups: Array<readonly T[]>
  terms: readonly SearchTerm[]
  missing: string[]
} {
  if (terms.length === 0) return { groups: [...groups], terms, missing: [] }
  const rows = prepareGroups(groups, describe)
  const all = rankGroups(rows, terms)
  const whole = { groups: itemsOf(all), terms, missing: [] }
  if (all.some((group) => group.length > 0)) return whole

  const kept = terms.filter((term) =>
    rows.some((group) =>
      group.some((row) => score([term], row, true) !== null),
    ),
  )
  if (kept.length === 0 || kept.length === terms.length) return whole
  const partial = rankGroups(rows, kept).map((group) =>
    group.filter(({ document }) => document.runsAtOnce !== true),
  )
  if (partial.every((group) => group.length === 0)) return whole

  const missing = new Map(
    terms
      .filter((term) => !kept.includes(term))
      .map((term) => [term.text, term.raw]),
  )
  return {
    groups: itemsOf(partial),
    terms: kept,
    missing: [...missing.values()],
  }
}

// Lists groups that `searchGroups` has ranked by their first rows: by score, then
// a row that does not run at once, then a title that starts with the input, then
// the given order. Empty groups are dropped. Without terms the groups are
// returned as they are.
export function sortGroupsByFirstRow<T, G extends { items: readonly T[] }>(
  groups: readonly G[],
  terms: readonly SearchTerm[],
  describe: (item: T) => SearchDocument,
): G[] {
  if (terms.length === 0) return [...groups]
  return groups
    .flatMap((group) =>
      group.items.slice(0, 1).map((item) => {
        const document = describe(item)
        // A row found only through a typo has no exact score.
        const prepared = prepare(document)
        const result =
          score(terms, prepared, false) ?? score(terms, prepared, true)
        return {
          group,
          total: result?.total ?? 0,
          runsAtOnce: document.runsAtOnce === true,
          leads: result?.leads === true,
        }
      }),
    )
    .sort(
      (a, b) =>
        b.total - a.total ||
        Number(a.runsAtOnce) - Number(b.runsAtOnce) ||
        Number(b.leads) - Number(a.leads),
    )
    .map(({ group }) => group)
}

export type SearchHit = {
  term: SearchTerm
  // The term is nowhere in the document as typed, so a word one typo away is
  // what matched.
  typos: boolean
}

export function searchHits(
  terms: readonly SearchTerm[],
  document: SearchDocument,
): SearchHit[] {
  const fields = document.fields.flatMap(([, text]) =>
    text === null || text === undefined ? [] : [target(text)],
  )
  return terms.map((term) => ({
    term,
    typos:
      numberStrength(term, document) === 0 &&
      fields.every((field) => strength(term, field, false) === 0),
  }))
}

// Start and end indexes into a string.
export type Range = readonly [start: number, end: number]

const graphemes = new Intl.Segmenter()

// `normalize`, keeping the range of `raw` that each character came from.
function normalizeWithOrigins(raw: string) {
  let text = ''
  const origins: Range[] = []
  // By grapheme, so that a half-width kana folds with its voiced mark.
  for (const { segment, index } of graphemes.segment(raw)) {
    const folded = fold(segment).replace(SEPARATORS, ' ')
    for (let i = 0; i < folded.length; i++) {
      const char = folded.charAt(i)
      if (char === ' ' && (text === '' || text.endsWith(' '))) continue
      text += char
      origins.push([index, index + segment.length])
    }
  }
  return { text: text.trimEnd(), origins }
}

// The rows of a list ask about the same strings once per word, and again on each
// input.
// shortcut: emptied when full, so a list with more distinct strings than this
// reuses little between inputs; raise the limit if typing there gets slow.
const HIGHLIGHT_CACHE_LIMIT = 10_000
const highlightCache = new Map<
  string,
  ReturnType<typeof normalizeWithOrigins> & { field: Target }
>()

function highlightTarget(raw: string) {
  let cached = highlightCache.get(raw)
  if (cached === undefined) {
    const normalized = normalizeWithOrigins(raw)
    cached = { ...normalized, field: target(normalized.text) }
    if (highlightCache.size >= HIGHLIGHT_CACHE_LIMIT) highlightCache.clear()
    highlightCache.set(raw, cached)
  }
  return cached
}

// The ranges of `raw` that `hit` matched. They may overlap.
export function matchRanges({ term, typos }: SearchHit, raw: string): Range[] {
  const { text, origins, field } = highlightTarget(raw)
  const found: Range[] = [
    ...occurrences(term, field),
    ...joinedOccurrences(term, field),
  ].map(({ start, end }) => [start, end])
  if (typos && allowsTypos(term)) {
    for (const { 0: word, index } of text.matchAll(/[a-z0-9]+/g)) {
      if (isOneTypoAway(term.joined, word)) {
        found.push([index, index + word.length])
      }
    }
  }
  return found.flatMap(([start, end]): Range[] => {
    const first = origins[start]
    const last = origins[end - 1]
    return first === undefined || last === undefined
      ? []
      : [[first[0], last[1]]]
  })
}

// The range of the digits of `number` that `hit` matched.
export function matchNumber(
  { term }: SearchHit,
  number: number,
  // Set when `number` is that of an issue or a PR.
  githubNumbers = false,
): Range[] {
  const digits = term.number
  return digits === null ||
    numberStrength(term, { numbers: [number], githubNumbers }) === 0
    ? []
    : [[0, digits.length]]
}
