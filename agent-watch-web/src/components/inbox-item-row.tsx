// For the spinner of the closing line.
import '#components/async-action-item.css'
import '#components/inbox-item-row.css'

import { LoaderCircle } from 'lucide-react'

import { formatSessionAge } from '#components/format-session-age'
import {
  type InboxItem,
  inboxItemTitle,
  inboxItemWaitingSince,
  inboxKindLabel,
} from '#inbox-items'
import { repositoryName } from '#nav-session-tree'
import {
  shouldShowUntilDoneResultPreview,
  untilDoneResultNote,
} from '#until-done-presentation'
import { usePageClockTime } from '#use-page-clock-time'

export function InboxItemRow({
  item,
  isMobile = false,
  closing = false,
}: {
  item: InboxItem
  isMobile?: boolean
  closing?: boolean
}) {
  const { session, waiting } = item
  const nowMs = usePageClockTime(1_000)
  const title = inboxItemTitle(item)
  const repository = session.repo.trim()
  const result = session.untilDoneResult
  // Why the session is back in the Inbox.
  const note =
    result !== undefined &&
    shouldShowUntilDoneResultPreview(result, session, nowMs)
      ? untilDoneResultNote(result)
      : ''
  const waitingSeconds = Math.max(
    0,
    Math.floor((nowMs - inboxItemWaitingSince(item)) / 1_000),
  )

  return (
    <span className={`inbox-item-row${isMobile ? ' is-mobile' : ''}`}>
      <span
        className={`inbox-item-kind${waiting.kind === 'Error' ? ' is-error' : ''}`}
      >
        {inboxKindLabel(waiting.kind)}
      </span>
      <span className="inbox-item-body">
        <strong className="inbox-item-title" title={title}>
          {title}
        </strong>
        <span
          className="inbox-item-origin"
          title={
            repository === ''
              ? session.title
              : `${session.title} · ${repository}`
          }
        >
          {session.title}
          {repository === '' ? null : (
            <>
              {' · '}
              <span className="inbox-item-repo">
                {repositoryName(repository)}
              </span>
            </>
          )}
        </span>
        {note === '' ? null : (
          <span
            className={`inbox-item-note${result?.outcome === 'failed' ? ' is-failed' : ''}`}
          >
            {note}
          </span>
        )}
        {closing ? (
          <span className="inbox-item-closing" role="status">
            <LoaderCircle
              className="async-action-spinner"
              aria-hidden="true"
              size={12}
            />
            Closing…
          </span>
        ) : null}
      </span>
      <span className="inbox-item-age">{formatSessionAge(waitingSeconds)}</span>
    </span>
  )
}
