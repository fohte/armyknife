// A query such as `tq` would match every task if the value always had the prefix.
export function searchableTaskNumber(query: string, number: number) {
  return /^tq-\d/i.test(query) ? `tq-${String(number)}` : String(number)
}
