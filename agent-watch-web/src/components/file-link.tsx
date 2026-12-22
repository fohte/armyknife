import { type ReactNode, useContext, useEffect } from 'react'

import { FileLinkView } from '#components/file-link-view'
import { useMarkdownSessionLinks } from '#components/markdown-session-links'
import type { FileReference } from '#file-reference'
import { useReference } from '#reference-store'
import {
  fileKey,
  FileScopeContext,
  ReferencedFilesContext,
} from '#referenced-files'

// Shows a path as a link once it is known to name a file, and as written until
// then.
export function FileLink({
  reference,
  children,
}: {
  reference: FileReference
  children: ReactNode
}) {
  const files = useContext(ReferencedFilesContext)
  const scope = useContext(FileScopeContext)
  const { isMobile = false } = useMarkdownSessionLinks()
  const key = scope === null ? null : fileKey(scope.sessionId, reference.path)
  useEffect(() => {
    if (key !== null) files?.request(key)
  }, [files, key])
  const found = useReference(files?.lookup, key)?.status === 'found'
  const content = useReference(files?.contents, key)
  if (!found || files === null || scope === null || key === null) {
    return <>{children}</>
  }
  const expanded = scope.openText === reference.text

  return (
    <FileLinkView
      reference={reference}
      content={content}
      expanded={expanded}
      onOpen={() => {
        // On a phone the button in the sheet reads the file, so it keeps an
        // open excerpt open.
        scope.show(expanded && !isMobile ? null : reference)
      }}
      onShowCard={() => {
        files.contents.load(key)
      }}
      sheet={isMobile}
    />
  )
}
