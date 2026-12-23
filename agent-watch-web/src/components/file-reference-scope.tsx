import {
  type ReactNode,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
} from 'react'

import { FileOverlay } from '#components/file-overlay'
import { FileView } from '#components/file-view'
import { useMarkdownSessionLinks } from '#components/markdown-session-links'
import type { FileReference } from '#file-reference'
import { useReference } from '#reference-store'
import {
  fileKey,
  FileScopeContext,
  ReferencedFilesContext,
} from '#referenced-files'

// Links the file paths in a message, and shows the excerpt of the chosen one
// under it.
export function FileReferenceScope({
  sessionId,
  children,
  folded = false,
  excerptClassName,
}: {
  sessionId: string
  children: ReactNode
  // Closes the excerpt, for a message that has been folded away.
  folded?: boolean
  excerptClassName?: string
}) {
  const files = useContext(ReferencedFilesContext)
  const { isMobile } = useMarkdownSessionLinks()
  const [open, setOpen] = useState<FileReference | null>(null)
  const [whole, setWhole] = useState(false)
  const content = useReference(
    files?.contents,
    open === null ? null : fileKey(sessionId, open.path),
  )
  const excerptRef = useRef<HTMLDivElement>(null)

  if (folded && open !== null) {
    setOpen(null)
    setWhole(false)
  }

  const scope = useMemo(
    () => ({
      sessionId,
      openText: open?.text ?? null,
      show: (reference: FileReference | null) => {
        setOpen(reference)
        if (reference !== null) {
          files?.contents.load(fileKey(sessionId, reference.path))
        }
      },
    }),
    [files, open, sessionId],
  )

  // The last message is at the bottom edge, so its excerpt opens out of sight.
  const hasAnswer = content?.status === 'found' || content?.status === 'missing'
  useEffect(() => {
    if (open !== null) {
      excerptRef.current?.scrollIntoView({ block: 'nearest' })
    }
  }, [open, hasAnswer])

  return (
    <FileScopeContext.Provider value={scope}>
      {children}
      {open === null ? null : (
        <div ref={excerptRef} className={excerptClassName}>
          <FileView
            key={open.text}
            form="inline"
            reference={open}
            content={content}
            mobile={isMobile}
            onClose={() => {
              setOpen(null)
            }}
            onOpenWhole={() => {
              setWhole(true)
              files?.contents.load(fileKey(sessionId, open.path))
            }}
          />
        </div>
      )}
      {open !== null && whole ? (
        <FileOverlay
          reference={open}
          content={content}
          mobile={isMobile}
          onClose={() => {
            setWhole(false)
          }}
        />
      ) : null}
    </FileScopeContext.Provider>
  )
}
