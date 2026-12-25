// The chosen labels of each question, as the draft storage holds them.
export function serializeSelections(selected: Record<string, string[]>) {
  const params = new URLSearchParams()
  for (const [question, choices] of Object.entries(selected)) {
    for (const choice of choices) params.append(question, choice)
  }
  return params.toString()
}

export function parseSelections(serialized: string) {
  const selected: Record<string, string[]> = {}
  for (const [question, choice] of new URLSearchParams(serialized)) {
    selected[question] = [...(selected[question] ?? []), choice]
  }
  return selected
}
