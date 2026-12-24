// For the spinner of the closing line.
import '#components/async-action-item.css'
import '#components/inbox-item-row.css'

import { LoaderCircle } from 'lucide-react'

import { formatSessionAge } from '#components/format-session-age'
import {
  type InboxItem,
  inboxItemTitle,
  inboxItemWaitingSince,
  inboxItemWaitResult,
  inboxKindLabel,
} from '#inbox-items'
import { repositoryName } from '#nav-session-tree'
import { getPageClockTime } from '#page-clock'
import {
  shouldShowUntilDoneResultPreview,
  untilDoneResultNote,
} from '#until-done-presentation'
import { usePageClockTime } from '#use-page-clock-time'

// A separate component so that the ticking clock re-renders only the age.
function InboxItemAge({ since }: { since: number }) {
  const nowMs = usePageClockTime(1_000)
  const seconds = Math.max(0, Math.floor((nowMs - since) / 1_000))
  return <span className="inbox-item-age">{formatSessionAge(seconds)}</span>
}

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
  const result = inboxItemWaitResult(item)
  const snapshotMs = getPageClockTime()
  // The note of a resumed wait expires, so only those rows follow the clock.
  const tracksResumedResult =
    result?.outcome === 'resumed' &&
    shouldShowUntilDoneResultPreview(result, session, snapshotMs)
  const liveMs = usePageClockTime(1_000, 0, tracksResumedResult)
  const nowMs = tracksResumedResult ? liveMs : snapshotMs
  const title = inboxItemTitle(item)
  const repository = session.repo.trim()
  // Why the session is back in the Inbox.
  const note =
    result !== undefined &&
    shouldShowUntilDoneResultPreview(result, session, nowMs)
      ? untilDoneResultNote(result)
      : ''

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
      <InboxItemAge since={inboxItemWaitingSince(item)} />
    </span>
  )
}
