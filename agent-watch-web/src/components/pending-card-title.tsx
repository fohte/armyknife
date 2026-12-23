import type { ComponentProps, ReactNode } from 'react'

import { FileReferenceScope } from '#components/file-reference-scope'
import { MarkdownMessage } from '#components/markdown-message'
import { ReferenceWriter } from '#components/markdown-reference-links'
import { type PendingItem, titleOf } from '#components/pending-cards-model'

export function PendingTitle({
  item,
  as,
}: {
  item: PendingItem
  as: 'link' | 'still'
}) {
  return item.kind === 'review' ? (
    titleOf(item)
  ) : (
    <MarkdownMessage asTitle={as}>{item.card.item.title}</MarkdownMessage>
  )
}

// Resolves what a title names, such as a file path or `proposal-3`, as the
// session that wrote the card does.
export function PendingTitleScope({
  item,
  children,
  ...excerptProps
}: {
  item: PendingItem
  children: ReactNode
} & Pick<
  ComponentProps<typeof FileReferenceScope>,
  'folded' | 'excerptClassName'
>) {
  if (item.kind === 'review') return children
  return (
    <ReferenceWriter.Provider value={item.card.sessionId}>
      <FileReferenceScope sessionId={item.card.sessionId} {...excerptProps}>
        {children}
      </FileReferenceScope>
    </ReferenceWriter.Provider>
  )
}
