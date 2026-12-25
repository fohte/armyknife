import { Result } from 'neverthrow'

type HastNode = {
  tagName?: string
  properties?: Record<string, unknown>
  data?: object | undefined
  children?: HastNode[]
}

const decode = Result.fromThrowable(decodeURIComponent)

// Keeps the destination of each link, as react-markdown empties one such as
// `Cargo.toml:12`, whose start reads as a scheme.
function keepHref(node: HastNode) {
  const href = node.properties?.['href']
  if (node.tagName === 'a' && typeof href === 'string') {
    node.data = { ...node.data, fileHref: decode(href).unwrapOr(href) }
  }
  node.children?.forEach(keepHref)
}

export function rehypeFileLinks() {
  return keepHref
}
