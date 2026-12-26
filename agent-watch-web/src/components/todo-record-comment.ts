// A line as the server writes it for a pasted image.
const IMAGE_LINE = /^!\[(?:\\.|[^\\\]])*\]\([^()\s]+\)$/

/** Takes the lines of images at the end of a comment off its text. */
export function splitCommentImages(comment: string) {
  const lines = comment.split('\n')
  let start = lines.length
  while (start > 0) {
    const line = (lines[start - 1] ?? '').trimEnd()
    if (line !== '' && !IMAGE_LINE.test(line)) break
    start -= 1
  }
  return {
    text: lines.slice(0, start).join('\n').trimEnd(),
    images: lines.slice(start).join('\n').trim(),
  }
}
