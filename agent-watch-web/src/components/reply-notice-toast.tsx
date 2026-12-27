import '#components/reply-notice-toast.css'

import { Check, X } from 'lucide-react'
import { Fragment } from 'react'

import type { ReplyNotice, ReplyToastEntry } from '#reply-notices'
import { sessionKindIcon } from '#session-kind-label'

type ReplyNoticeToastProps = {
  entries: readonly ReplyToastEntry[]
  grouped: boolean
  onOpen: (notice: ReplyNotice) => void
  onDismiss: (sessionId: string) => void
  onDismissAll: () => void
}

function ReplyNoticeIcon({ kind }: { kind: string }) {
  if (kind === 'Replied') return <Check aria-hidden="true" size={14} />
  const Icon = sessionKindIcon(kind)
  return <Icon aria-hidden="true" size={14} />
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
          <h2>{sessionCountLabel(entries.length)}</h2>
          <button
            aria-label="Dismiss replies from all sessions"
            className="reply-notice-toast-dismiss"
            type="button"
            onClick={onDismissAll}
          >
            <X aria-hidden="true" size={14} />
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
                type="button"
                onClick={() => {
                  onOpen(notice)
                }}
              >
                <ReplyNoticeIcon kind={notice.iconKind} />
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
      </section>
    )
  }

  return (
    <Fragment>
      {[...entries].reverse().map(({ notice }) => (
        <article
          aria-label={`${notice.kind} reply from ${notice.sessionTitle}`}
          className="reply-notice-toast"
          key={notice.sessionId}
        >
          <div className="reply-notice-toast-heading">
            <span className="reply-notice-toast-kind" data-kind={notice.kind}>
              <ReplyNoticeIcon kind={notice.iconKind} />
              {notice.kind}
            </span>
            <button
              aria-label={dismissLabel(notice.sessionTitle)}
              className="reply-notice-toast-dismiss"
              type="button"
              onClick={() => {
                onDismiss(notice.sessionId)
              }}
            >
              <X aria-hidden="true" size={14} />
            </button>
          </div>
          <button
            aria-label={`Open ${notice.kind} reply from ${notice.sessionTitle}${notice.detail === null ? '' : `: ${notice.detail}`}`}
            className="reply-notice-toast-open"
            type="button"
            onClick={() => {
              onOpen(notice)
            }}
          >
            <span className="reply-notice-toast-session">
              {notice.sessionTitle}
            </span>
            {notice.detail === null || notice.detail === '' ? null : (
              <span
                className="reply-notice-toast-detail"
                data-kind={notice.kind}
              >
                {notice.detail}
              </span>
            )}
            <span className="reply-notice-toast-open-label">Open</span>
          </button>
        </article>
      ))}
    </Fragment>
  )
}
