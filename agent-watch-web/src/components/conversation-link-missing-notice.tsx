import '#components/conversation-link-missing-notice.css'

import { Button } from '@fohte/ui/button'
import { Unlink, X } from 'lucide-react'

type ConversationLinkMissingNoticeProps = {
  onDismiss: () => void
}

export function ConversationLinkMissingNotice({
  onDismiss,
}: ConversationLinkMissingNoticeProps) {
  return (
    <div className="conversation-link-missing-notice" role="status">
      <div className="conversation-link-missing-content">
        <Unlink
          aria-hidden="true"
          className="conversation-link-missing-icon"
          size={15}
        />
        <div className="conversation-link-missing-copy">
          <p>The linked message is no longer in this session</p>
          <p>Showing the latest messages.</p>
        </div>
      </div>
      <Button
        aria-label="Dismiss"
        className="conversation-link-missing-dismiss"
        type="button"
        variant="plain"
        onClick={onDismiss}
      >
        <X aria-hidden="true" size={16} />
      </Button>
    </div>
  )
}
