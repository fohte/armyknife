import { type ReactNode, useContext } from 'react'

import { FileLink } from '#components/file-link'
import { ReferencesAsWritten } from '#components/markdown-reference-links'
import { fileReference, parseFileLink } from '#file-reference'

type LabelNode = {
  type: string
  tagName?: string
  value?: string
  data?: object | undefined
  children?: LabelNode[]
}

// Null for a label with an image, which has a click of its own.
function labelText(node: LabelNode): string | null {
  if (node.tagName === 'img') return null
  if (node.type === 'text') return node.value ?? ''
  const parts = (node.children ?? []).map(labelText)
  return parts.includes(null) ? null : parts.join('')
}

// Shows a link to a file of the repository as a file link, once the file is
// found. A label that says more than the path stays before it.
export function FileAnchor({
  node,
  label,
  children,
}: {
  node: LabelNode
  label: ReactNode
  // The link as shown until then.
  children: ReactNode
}) {
  const asWritten = useContext(ReferencesAsWritten)
  const { data } = node
  const href =
    data !== undefined && 'fileHref' in data ? String(data.fileHref) : null
  const target = asWritten || href === null ? null : parseFileLink(href)
  const text = labelText(node)
  if (target === null || text === null) return children
  const named = parseFileLink(text.trim())
  const onlyNames =
    named !== null &&
    (target.path === named.path || target.path.endsWith(`/${named.path}`))
  return (
    <FileLink
      reference={
        onlyNames && target.lines === null
          ? fileReference(target.path, named.lines)
          : target
      }
      prefix={onlyNames ? undefined : label}
    >
      {children}
    </FileLink>
  )
}
