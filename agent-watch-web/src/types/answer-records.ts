export type TodoResolutionRecord = {
  seq: number
  title: string
  resolution: 'completed' | 'rejected'
  comment: string | null
}

export type ProposalAnswerRecord = {
  seq: number
  title: string
  // Null when none of the options fit.
  choice: string | null
  comment: string | null
  // The attached files that are not images.
  files?: string[]
}
