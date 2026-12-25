export function formatDirectoryName(path: string): string {
  const name = path.split('/').filter(Boolean).slice(-2).join('/')
  return name === '' ? path : name
}
