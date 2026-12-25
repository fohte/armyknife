// The number of items at the start for which `isBefore` holds, in a list where
// they all come first. A binary search, so only a few items are looked at.
export function partitionPoint(
  length: number,
  isBefore: (i: number) => boolean,
) {
  let low = 0
  let high = length
  while (low < high) {
    const middle = Math.floor((low + high) / 2)
    if (isBefore(middle)) low = middle + 1
    else high = middle
  }
  return low
}
