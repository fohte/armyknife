export function initials(author: string) {
  return author.replace(/^@/, '').slice(0, 1).toUpperCase()
}
