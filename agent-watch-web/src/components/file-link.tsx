import { type ReactNode, useContext, useEffect } from 'react'

import { FileLinkView } from '#components/file-link-view'
import { useMarkdownSessionLinks } from '#components/markdown-session-links'
import { type FileReference, fileReference } from '#file-reference'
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
  prefix,
  children,
}: {
  reference: FileReference
  // Shown before the link once there is one.
  prefix?: ReactNode
  children: ReactNode
}) {
  const files = useContext(ReferencedFilesContext)
  const scope = useContext(FileScopeContext)
  const { isMobile = false } = useMarkdownSessionLinks()
  const key = scope === null ? null : fileKey(scope.sessionId, reference.path)
  useEffect(() => {
    if (key !== null) files?.request(key)
  }, [files, key])
  const found = useReference(files?.lookup, key)
  // The path as shown, which also reads the file, so that every way of writing
  // one reference shares its content and its excerpt.
  const path = found?.status === 'found' ? found.value : null
  const contentKey =
    scope === null || path === null ? null : fileKey(scope.sessionId, path)
  const content = useReference(files?.contents, contentKey)
  if (
    files === null ||
    scope === null ||
    path === null ||
    contentKey === null
  ) {
    return <>{children}</>
  }
  const shown = fileReference(path, reference.lines)
  const expanded = scope.openText === shown.text

  const link = (
    <FileLinkView
      reference={shown}
      content={content}
      expanded={expanded}
      onOpen={() => {
        // On a phone the button in the sheet reads the file, so it keeps an
        // open excerpt open.
        scope.show(expanded && !isMobile ? null : shown)
      }}
      onShowCard={() => {
        files.contents.load(contentKey)
      }}
      sheet={isMobile}
    />
  )
  return prefix === undefined ? (
    link
  ) : (
    <>
      {prefix} {link}
    </>
  )
}
