import { requestJson } from '#api-requests'

function isLabelsResponse(value: unknown): value is string[] {
  return (
    Array.isArray(value) && value.every((label) => typeof label === 'string')
  )
}

export function getRepositoryLabels(repository: string) {
  const [owner, name] = repository.split('/')
  return requestJson(
    `/api/repositories/${encodeURIComponent(owner ?? '')}/${encodeURIComponent(name ?? '')}/labels`,
    isLabelsResponse,
  )
}
