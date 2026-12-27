import '#components/reply-notice-toast.css'

import { Check, GitMerge, X } from 'lucide-react'
import { Fragment } from 'react'

import { keepFocusOnRemoval } from '#components/keep-focus-on-removal'
import type { ReplyNotice, ReplyToastEntry } from '#reply-notices'
import { sessionKindIcon } from '#session-kind-label'

type ReplyNoticeToastProps = {
  entries: readonly ReplyToastEntry[]
  grouped: boolean
  onOpen: (notice: ReplyNotice) => void
  onDismiss: (sessionId: string) => void
  onDismissAll: () => void
}

function ReplyNoticeIcon({
  kind,
  size = 14,
  className,
}: {
  kind: string
  size?: number
  className?: string
}) {
  const Icon =
    kind === 'Replied'
      ? Check
      : kind === 'Merge'
        ? GitMerge
        : sessionKindIcon(kind)
  return <Icon aria-hidden="true" className={className} size={size} />
}

function dismissLabel(sessionTitle: string) {
  return `Dismiss reply from ${sessionTitle}`
}

function sessionCountLabel(count: number) {
  return `${String(count)} session${count === 1 ? '' : 's'} replied`
}

export function ReplyNoticeToast({
  entries,
  grouped,
  onOpen,
  onDismiss,
  onDismissAll,
}: ReplyNoticeToastProps) {
  if (entries.length === 0) return null

  if (grouped) {
    return (
      <section
        aria-label={sessionCountLabel(entries.length)}
        className="reply-notice-toast reply-notice-toast--grouped"
      >
        <div className="reply-notice-toast-heading">
          <div className="reply-notice-toast-group-title">
            <ReplyNoticeIcon
              className="reply-notice-toast-group-icon"
              kind="Question"
            />
            <h2>{sessionCountLabel(entries.length)}</h2>
          </div>
          <button
            aria-label="Dismiss replies from all sessions"
            className="reply-notice-toast-dismiss"
            ref={keepFocusOnRemoval}
            type="button"
            onClick={onDismissAll}
          >
            <X aria-hidden="true" size={13} />
          </button>
        </div>
        <div
          aria-label="Sessions with new replies"
          className="reply-notice-toast-rows"
          role="list"
        >
          {entries.map(({ notice }) => (
            <div
              className="reply-notice-toast-row"
              key={notice.sessionId}
              role="listitem"
            >
              <button
                aria-label={`Open ${notice.kind} reply from ${notice.sessionTitle}`}
                className="reply-notice-toast-row-open"
                data-kind={notice.kind}
                ref={keepFocusOnRemoval}
                type="button"
                onClick={() => {
                  onOpen(notice)
                }}
              >
                <ReplyNoticeIcon
                  className="reply-notice-toast-row-icon"
                  kind={notice.iconKind}
                />
                <span
                  className="reply-notice-toast-kind"
                  data-kind={notice.kind}
                >
                  {notice.kind}
                </span>
                <span className="reply-notice-toast-session">
                  {notice.sessionTitle}
                </span>
              </button>
            </div>
          ))}
        </div>
        <span
          aria-hidden="true"
          className="reply-notice-toast-auto-dismiss-bar"
        />
      </section>
    )
  }

  return (
    <Fragment>
      {entries.map(({ notice }) => (
        <article
          aria-label={`${notice.kind} reply from ${notice.sessionTitle}`}
          className="reply-notice-toast"
          key={notice.sessionId}
        >
          <span className="reply-notice-toast-icon" data-kind={notice.kind}>
            <ReplyNoticeIcon kind={notice.iconKind} size={16} />
          </span>
          <button
            aria-label={`Open ${notice.kind} reply from ${notice.sessionTitle}${notice.detail === null ? '' : `: ${notice.detail}`}`}
            className="reply-notice-toast-open"
            ref={keepFocusOnRemoval}
            type="button"
            onClick={() => {
              onOpen(notice)
            }}
          >
            <strong className="reply-notice-toast-kind">{notice.kind}</strong>
            <span className="reply-notice-toast-session">
              {notice.sessionTitle}
            </span>
            {notice.detail === null || notice.detail === '' ? null : (
              <span className="reply-notice-toast-detail">{notice.detail}</span>
            )}
            <span className="reply-notice-toast-open-label">Open</span>
          </button>
          <button
            aria-label={dismissLabel(notice.sessionTitle)}
            className="reply-notice-toast-dismiss"
            ref={keepFocusOnRemoval}
            type="button"
            onClick={() => {
              onDismiss(notice.sessionId)
            }}
          >
            <X aria-hidden="true" size={13} />
          </button>
          <span
            aria-hidden="true"
            className="reply-notice-toast-auto-dismiss-bar"
          />
        </article>
      ))}
    </Fragment>
  )
}
