import type { LineRange } from '#file-reference'

type HastNode = {
  type: string
  tagName?: string
  properties?: Record<string, unknown>
  children?: HastNode[]
  position?: { start: { line: number }; end: { line: number } } | undefined
}

// A node built by another plugin has no position of its own.
function sourceLines(node: HastNode): LineRange[] {
  return node.position === undefined
    ? (node.children ?? []).flatMap(sourceLines)
    : [{ start: node.position.start.line, end: node.position.end.line }]
}

// Wraps the blocks of a document that hold the given lines of its source.
export function rehypeHighlightLines(lines: LineRange) {
  return (tree: { children: HastNode[] }) => {
    const holding = tree.children.flatMap((child, index) =>
      sourceLines(child).some(
        ({ start, end }) => start <= lines.end && end >= lines.start,
      )
        ? [index]
        : [],
    )
    const first = holding.at(0)
    const last = holding.at(-1)
    if (first === undefined || last === undefined) return
    tree.children.splice(first, last - first + 1, {
      type: 'element',
      tagName: 'div',
      properties: { className: ['file-view-target'], dataFileTarget: '' },
      children: tree.children.slice(first, last + 1),
    })
  }
}
