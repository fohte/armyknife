import '#components/file-overlay.css'

import { useEffect, useLayoutEffect, useRef } from 'react'
import { createPortal } from 'react-dom'

import { FileView, type FileViewProps } from '#components/file-view'

// The whole file over the conversation. A phone raises it from the bottom.
export function FileOverlay({
  onClose,
  ...view
}: Omit<FileViewProps, 'form' | 'onOpenWhole'>) {
  const dialogRef = useRef<HTMLDialogElement>(null)
  const pressedOutsideRef = useRef(false)

  // Before the passive effects of the view inside, which measure it.
  useLayoutEffect(() => {
    const dialog = dialogRef.current
    if (dialog !== null && !dialog.open) dialog.showModal()
  }, [])

  // A list or a sheet under this dialog listens for Esc too, and the focus can
  // fall to the body, for example when the jump button goes away.
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== 'Escape' || event.isComposing) return
      const target = event.target instanceof Element ? event.target : null
      // The sheet of a link in the file is inside this dialog and closes itself.
      const sheet = target?.closest('.mobile-sheet-overlay') ?? null
      if (sheet !== null && dialogRef.current?.contains(sheet) === true) return
      event.stopPropagation()
      const dialog = target?.closest('dialog') ?? null
      // A dialog opened from the file, such as an enlarged image, closes itself.
      if (dialog !== null && dialog !== dialogRef.current) return
      event.preventDefault()
      dialogRef.current?.close()
    }
    window.addEventListener('keydown', onKeyDown, true)
    return () => {
      window.removeEventListener('keydown', onKeyDown, true)
    }
  }, [])

  // However it closes, the dialog reports it with a close event, after
  // returning the focus to what opened it.
  const close = () => {
    dialogRef.current?.close()
  }

  return createPortal(
    <dialog
      aria-label="File"
      aria-modal="true"
      className="file-overlay"
      data-mobile={view.mobile === true ? 'true' : undefined}
      ref={dialogRef}
      onClose={onClose}
      onPointerDown={(event) => {
        pressedOutsideRef.current = event.target === event.currentTarget
      }}
      onClick={(event) => {
        event.stopPropagation()
        // A text selection that ends outside is not a press outside.
        if (pressedOutsideRef.current && event.target === event.currentTarget) {
          close()
        }
      }}
    >
      <div className="file-overlay-frame">
        <FileView {...view} form="overlay" onClose={close} />
      </div>
    </dialog>,
    document.body,
  )
}
