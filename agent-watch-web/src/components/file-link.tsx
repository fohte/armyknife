import { type ReactNode, useContext, useEffect } from 'react'

import { FileCardBody } from '#components/file-card-body'
import { FileMissingNotice } from '#components/file-missing-notice'
import { useMarkdownSessionLinks } from '#components/markdown-session-links'
import type { ReferenceCardContent } from '#components/reference-card'
import { ReferenceLink } from '#components/reference-link'
import type { FileReference, LineRange } from '#file-reference'
import { type ReferenceEntry, useReference } from '#reference-store'
import {
  fileKey,
  FileScopeContext,
  ReferencedFilesContext,
} from '#referenced-files'

const fileIconPath =
  'M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7zM14 2v4a2 2 0 0 0 2 2h4M10 12.5 8 15l2 2.5M14 12.5l2 2.5-2 2.5'

function cardDetails(
  content: ReferenceEntry<string> | undefined,
  lines: LineRange | null,
): Pick<ReferenceCardContent, 'status' | 'body'> {
  switch (content?.status) {
    case undefined:
    case 'loading':
      return { status: 'loading' }
    case 'failed':
      return { status: 'failed' }
    case 'missing':
      return {
        body: <FileMissingNotice className="reference-card-message" />,
      }
    case 'found':
      return { body: <FileCardBody content={content.value} lines={lines} /> }
  }
}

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
    <ReferenceLink
      href="#"
      opensInPlace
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
      state={{
        icon: fileIconPath,
        color: 'var(--aw-text-muted)',
        label: 'File',
      }}
      identifier={reference.text}
      card={{
        icon: fileIconPath,
        reference: reference.text,
        ...cardDetails(content, reference.lines),
        hint: 'Click to read the file',
        actionLabel: 'Read the file',
      }}
    />
  )
}
