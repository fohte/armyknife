import { inboxKindLabel } from '#inbox-items'
import type { ReferencedCard } from '#referenced-items'
import type { ChatItem, SettledPermission } from '#types'

export type SettledWord =
  | 'answered'
  | 'approved'
  | 'no answer'
  | 'done'
  | 'rejected'
  | 'reviewed'
  | 'resumed'
  | 'merged'
  | 'withdrawn'

// What the cards of a settled item show.
export type SettledCard = {
  // The chosen option of a proposal.
  choice: number | null
  // The answer to each question, in the order of the card.
  answers: readonly (string | null)[] | null
}

// How an item that is still shown was settled.
export type SettledOutcome = {
  // As `inboxKindLabel` names the item.
  kind: string
  word: SettledWord
  at: string
  // The chosen option or the answers.
  detail?: string
  card: SettledCard
}

type QuestionMessage = Extract<ChatItem, { type: 'question' }>

// The latest question of the conversation that asks what `asked` asked, once it
// has a result: an answer, or that it ended without one. A waiting one has its
// request ID, or neither of those.
export function findEndedQuestion(
  messages: readonly ChatItem[],
  asked: ChatItem | undefined,
): QuestionMessage | undefined {
  if (asked?.type !== 'question') return undefined
  const prompts = ({ questions }: QuestionMessage) =>
    JSON.stringify(questions.map(({ question }) => question))
  const wanted = prompts(asked)
  const latest = messages.findLast(
    (message): message is QuestionMessage =>
      message.type === 'question' && prompts(message) === wanted,
  )
  if (latest === undefined || latest.requestId !== undefined) return undefined
  const ended =
    latest.cancelled === true ||
    latest.questions.some(({ answer }) => answer !== null)
  return ended ? latest : undefined
}

// Falls back to the usual word of the kind while its result is not known.
export function settledOutcome({
  kind,
  card,
  question,
  closedAt,
  permission,
  knownAt,
}: {
  kind: string
  // The proposal or to-do, once looked up.
  card?: ReferencedCard | undefined
  // The question, once it has ended.
  question?: QuestionMessage | undefined
  // When the pull request was closed.
  closedAt?: string | undefined
  // How the permission request ended, once that is recorded.
  permission?: SettledPermission | undefined
  // When this screen learned that the item was settled.
  knownAt: string
}): SettledOutcome {
  // A card still said to wait is an answer from before the item was settled.
  const resolved = card?.state === 'waiting' ? undefined : card
  const outcome = (
    word: SettledWord,
    {
      detail,
      choice = null,
      answers = null,
    }: { detail?: string | undefined } & Partial<SettledCard> = {},
  ): SettledOutcome => ({
    kind: inboxKindLabel(kind),
    word,
    at: resolved?.resolvedAt ?? closedAt ?? knownAt,
    ...(detail === undefined ? {} : { detail }),
    card: { choice, answers },
  })

  if (resolved?.state === 'withdrawn') return outcome('withdrawn')
  switch (kind) {
    case 'Proposal': {
      const index = resolved?.options?.findIndex(({ chosen }) => chosen) ?? -1
      return outcome('answered', {
        detail: resolved?.options?.[index]?.label,
        choice: index === -1 ? null : index,
      })
    }
    case 'Todo':
      return outcome(resolved?.rejected === true ? 'rejected' : 'done')
    case 'Question': {
      const answers = question?.questions.map(({ answer }) => answer) ?? null
      const given = answers?.filter((answer) => answer !== null) ?? []
      if (given.length > 0) {
        return outcome('answered', { detail: given.join(', '), answers })
      }
      return outcome(question?.cancelled === true ? 'no answer' : 'answered')
    }
    case 'Review':
      return outcome('reviewed')
    case 'Error':
      return outcome('resumed')
    case 'Merge':
      return outcome('merged')
    case 'Approve':
    case 'Plan':
      return permission === undefined
        ? outcome('answered')
        : { ...outcome(permission.outcome), at: permission.settledAt }
    default:
      return outcome('answered')
  }
}

export function settledWordLabel(word: SettledWord) {
  return word.charAt(0).toUpperCase() + word.slice(1)
}
