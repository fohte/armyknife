import { FileCardBody } from '#components/file-card-body'
import { fileIconPath } from '#components/file-icon'
import { FileMissingNotice } from '#components/file-missing-notice'
import type { ReferenceCardContent } from '#components/reference-card'
import {
  ReferenceLink,
  type ReferenceLinkProps,
} from '#components/reference-link'
import type { FileReference, LineRange } from '#file-reference'
import type { ReferenceEntry } from '#reference-store'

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

// The link a path becomes once it is known to name a file.
export function FileLinkView({
  reference,
  content,
  ...linkProps
}: {
  reference: FileReference
  // Absent until the content is first asked for.
  content: ReferenceEntry<string> | undefined
} & Pick<
  ReferenceLinkProps,
  'expanded' | 'onOpen' | 'onShowCard' | 'sheet' | 'open'
>) {
  return (
    <ReferenceLink
      {...linkProps}
      href="#"
      opensInPlace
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
