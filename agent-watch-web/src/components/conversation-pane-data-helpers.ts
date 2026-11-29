import type { ConversationResponse } from '#types'

export const EMPTY_CONVERSATION: ConversationResponse = {
  messages: [],
  backgroundTasks: [],
  skills: [],
  start: 0,
  total: 0,
  hasUnansweredProposal: false,
  activeQuestionIndex: null,
}

export function mergeMessageImageSources(
  ...maps: readonly (
    Record<string, Record<string, string | null>> | undefined
  )[]
): Record<string, Record<string, string | null>> | undefined {
  const merged: Record<string, Record<string, string | null>> = {}
  for (const map of maps) {
    if (map === undefined) continue
    for (const [index, sources] of Object.entries(map)) {
      merged[index] = sources
    }
  }
  return Object.keys(merged).length === 0 ? undefined : merged
}

export function shiftMessageImageSources(
  sources: Record<string, Record<string, string | null>> | undefined,
  offset: number,
): Record<string, Record<string, string | null>> | undefined {
  if (sources === undefined || offset === 0) return sources
  return Object.fromEntries(
    Object.entries(sources).map(([index, source]) => [
      String(Number(index) + offset),
      source,
    ]),
  )
}
