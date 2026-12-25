import '#components/composer.css'

import { Button } from '@fohte/ui/button'
import { ArrowUp, Plus, X } from 'lucide-react'
import type { ReactNode } from 'react'

import type { AttachmentPreview } from '#components/attachment-preview-list'
import { ImageLightbox } from '#components/image-lightbox'
import { formatFileSize } from '#lib/format-file-size'

type ComposerSendState = 'on' | 'dim' | 'off'

export type ComposerProps = {
  children: ReactNode
  attachments?: readonly AttachmentPreview[]
  onRemoveAttachment?: (id: string) => void
  onAddAttachments?: (() => void) | undefined
  sendState: ComposerSendState
  keyHint?: ReactNode
  keyHint2?: ReactNode
  // Replaces the key hints in the footer.
  footerControls?: ReactNode
  // Without it the send button submits the surrounding form.
  onSend?: () => void
  addLabel?: string
  statusText?: string
  statusRole?: 'status' | 'alert'
  sendLabel?: string
  isMobile?: boolean
  isBusy?: boolean
  addDisabled?: boolean
  trailingAction?: ReactNode
}

export function Composer({
  children,
  attachments = [],
  onRemoveAttachment,
  onAddAttachments,
  sendState,
  keyHint,
  keyHint2,
  footerControls,
  onSend,
  addLabel = 'Add attachment',
  statusText,
  statusRole = 'status',
  sendLabel = 'Send message',
  isMobile = false,
  isBusy = false,
  addDisabled = false,
  trailingAction,
}: ComposerProps) {
  return (
    <div className="composer-shell" data-mobile={isMobile ? 'true' : undefined}>
      <div className="composer-box" aria-busy={isBusy}>
        {attachments.length > 0 ? (
          <ul className="composer-attachments" aria-label="Attachments">
            {attachments.map((attachment) => (
              <li className="composer-attachment" key={attachment.id}>
                <div className="composer-attachment-preview">
                  {attachment.previewUrl === null ? (
                    <>
                      <span className="composer-attachment-name">
                        {attachment.name}
                      </span>
                      <small className="composer-attachment-size">
                        {formatFileSize(attachment.size)}
                      </small>
                    </>
                  ) : (
                    <ImageLightbox
                      src={attachment.previewUrl}
                      alt={attachment.name}
                      imageClassName="composer-attachment-image"
                      triggerClassName="composer-attachment-image-trigger"
                    />
                  )}
                </div>
                {onRemoveAttachment === undefined ? null : (
                  <Button
                    className="composer-attachment-remove"
                    type="button"
                    variant="plain"
                    aria-label={`Remove ${attachment.name}`}
                    onClick={() => {
                      onRemoveAttachment(attachment.id)
                    }}
                  >
                    <span
                      className="composer-attachment-remove-face"
                      aria-hidden="true"
                    >
                      <X aria-hidden="true" size={12} strokeWidth={3} />
                    </span>
                  </Button>
                )}
              </li>
            ))}
          </ul>
        ) : null}
        <div className="composer-input-slot">{children}</div>
        <div className="composer-footer">
          {onAddAttachments === undefined ? null : (
            <Button
              className="composer-add-button"
              type="button"
              variant="plain"
              aria-label={addLabel}
              title={addLabel}
              disabled={addDisabled}
              onClick={onAddAttachments}
            >
              <Plus aria-hidden="true" size={isMobile ? 22 : 18} />
            </Button>
          )}
          {footerControls ?? <div className="composer-key-hint">{keyHint}</div>}
          {keyHint2 === undefined ? null : (
            <div className="composer-key-hint2">{keyHint2}</div>
          )}
          <div className="composer-send-actions">
            {trailingAction}
            <Button
              className={`composer-send-button composer-send-button--${sendState}`}
              type={onSend === undefined ? 'submit' : 'button'}
              onClick={onSend}
              variant="plain"
              aria-label={sendLabel}
              disabled={sendState !== 'on'}
            >
              <ArrowUp aria-hidden="true" size={isMobile ? 22 : 18} />
            </Button>
          </div>
        </div>
      </div>
      {statusText === undefined || statusText === '' ? null : (
        <div className="composer-status" role={statusRole}>
          {statusText}
        </div>
      )}
    </div>
  )
}
