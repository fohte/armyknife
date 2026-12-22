import type { JsonValue } from '#types'

export type JsonObject = { [key: string]: JsonValue }
export type JsonPathPart = string | number

export function isJsonObject(value: JsonValue): value is JsonObject {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
}

export function updateAtPath(
  value: JsonValue,
  path: readonly JsonPathPart[],
  nextValue: JsonValue,
): JsonValue {
  const [part, ...remaining] = path
  if (part === undefined) return nextValue
  if (Array.isArray(value) && typeof part === 'number') {
    return value.map((item, index) =>
      index === part ? updateAtPath(item, remaining, nextValue) : item,
    )
  }
  if (isJsonObject(value) && typeof part === 'string') {
    return {
      ...value,
      [part]: updateAtPath(value[part] ?? null, remaining, nextValue),
    }
  }
  return value
}
