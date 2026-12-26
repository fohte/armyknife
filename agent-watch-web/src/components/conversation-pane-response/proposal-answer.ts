import { hasValidOptionalFileNames } from '#components/conversation-pane-response/todo-resolution'

export function hasValidOptionalProposalAnswer(
  value: Record<string, unknown>,
): boolean {
  const answer = value['proposalAnswer']
  if (answer === undefined) return true
  return (
    typeof answer === 'object' &&
    answer !== null &&
    'seq' in answer &&
    typeof answer.seq === 'number' &&
    'title' in answer &&
    typeof answer.title === 'string' &&
    'choice' in answer &&
    (answer.choice === null || typeof answer.choice === 'string') &&
    'comment' in answer &&
    (answer.comment === null || typeof answer.comment === 'string') &&
    hasValidOptionalFileNames({ ...answer })
  )
}
