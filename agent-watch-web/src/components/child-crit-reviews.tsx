import '#components/child-crit-reviews.css'

import { Button } from '@fohte/ui/button'
import { X } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'

import { getPendingCritReviewUrl } from '#components/conversation-crit-url'
import { MobileSheet } from '#components/mobile-sheet'
import {
  type SessionElapsedStore,
  useSessionElapsedStartedAt,
  useSessionElapsedStore,
} from '#components/session-elapsed-context'
import { UNTITLED_SESSION_TITLE } from '#components/session-heading'
import { WebUiPane } from '#components/web-ui-pane'
import type { Session } from '#types'
import { useLiveElapsedOffsetSeconds } from '#use-live-elapsed-offset-seconds'

const REVIEW_TITLE = 'crit のレビュー'
// Popups that handle their own Escape while the list is open.
const ESCAPE_OWNERS =
  '[role="dialog"], [aria-modal="true"], [role="menu"], [role="listbox"]'

type ChildCritReviewsProps = {
  sessionId: string
  sessions: readonly Session[]
  isMobile: boolean
  hidden?: boolean
  defaultOpen?: boolean
  onSelectSession: (id: string) => void
}

type CritTarget = { url: string; exposedUrl: string | null }

export function ChildCritReviews({
  sessionId,
  sessions,
  isMobile,
  hidden = false,
  defaultOpen = false,
  onSelectSession,
}: ChildCritReviewsProps) {
  const elapsedStore = useSessionElapsedStore()
  const reviews = hidden
    ? []
    : pendingReviews(sessions, sessionId, elapsedStore)
  const [open, setOpen] = useState(defaultOpen)
  const [selection, setSelection] = useState<{
    id: string
    index: number
  } | null>(null)
  const [crit, setCrit] = useState<CritTarget | null>(null)
  const rootRef = useRef<HTMLDivElement>(null)
  const lineRef = useRef<HTMLButtonElement>(null)

  // When the open item disappears, the one that takes its place opens.
  const found = reviews.findIndex(({ session }) => session.id === selection?.id)
  const openIndex =
    found === -1 ? Math.min(selection?.index ?? 0, reviews.length - 1) : found
  const openId = reviews[openIndex]?.session.id
  if (
    openId !== undefined &&
    (openId !== selection?.id || openIndex !== selection.index)
  ) {
    setSelection({ id: openId, index: openIndex })
  }
  // A review that arrives later must not reopen the list by itself.
  if (open && reviews.length === 0) setOpen(false)

  const escapeClosesList = open && !isMobile && crit === null
  useEffect(() => {
    if (!escapeClosesList) return
    const onKeyDown = (event: KeyboardEvent) => {
      if (
        event.key !== 'Escape' ||
        event.isComposing ||
        (event.target instanceof Element &&
          event.target.closest(ESCAPE_OWNERS) !== null)
      ) {
        return
      }
      event.preventDefault()
      // The composer interrupts the session on Escape.
      event.stopPropagation()
      if (rootRef.current?.contains(document.activeElement) === true) {
        lineRef.current?.focus()
      }
      setOpen(false)
    }
    document.addEventListener('keydown', onKeyDown, true)
    return () => {
      document.removeEventListener('keydown', onKeyDown, true)
    }
  }, [escapeClosesList])

  const head = `${String(reviews.length)} waiting for you`
  const single = reviews.length === 1
  const items = reviews.map(({ session, target }, index) => {
    const expanded = index === openIndex
    const from = `From ${session.title || UNTITLED_SESSION_TITLE}`
    return (
      <div key={session.id} className="child-crit-review">
        <Button
          type="button"
          variant="plain"
          className="child-crit-review-row"
          aria-expanded={expanded}
          onClick={() => {
            setSelection({ id: session.id, index })
          }}
        >
          <span className="child-crit-review-kind">Review</span>
          <span className="child-crit-review-heading">
            <strong>{REVIEW_TITLE}</strong>
            {expanded ? null : <span>{from}</span>}
          </span>
          <span className="child-crit-review-chevron" aria-hidden="true">
            {expanded ? '▾' : '▸'}
          </span>
        </Button>
        {expanded ? (
          <div className="child-crit-review-body">
            <a
              href={`#${encodeURIComponent(session.id)}`}
              onClick={(event) => {
                event.preventDefault()
                onSelectSession(session.id)
              }}
            >
              <span>{from} ↗</span>
            </a>
            <WaitingSince session={session} />
            <Button
              type="button"
              variant="solid"
              className="child-crit-review-open"
              onClick={() => {
                setCrit(target)
              }}
            >
              Review in crit →
            </Button>
          </div>
        ) : null}
      </div>
    )
  })

  return (
    <>
      {reviews.length === 0 ? null : (
        <div
          className="child-crit-reviews"
          data-mobile={isMobile ? 'true' : undefined}
          ref={rootRef}
        >
          <Button
            ref={lineRef}
            type="button"
            variant="plain"
            className="child-crit-reviews-line"
            aria-expanded={open}
            onClick={() => {
              // The list always starts from the longest waiting item.
              setSelection(null)
              setOpen(!open)
            }}
          >
            <span className="child-crit-reviews-dot" aria-hidden="true" />
            <span className="child-crit-reviews-label">
              {single ? 'Review' : head}
            </span>
            <span
              className={
                single ? 'child-crit-reviews-title' : 'child-crit-reviews-count'
              }
            >
              {single ? REVIEW_TITLE : `${String(reviews.length)} reviews`}
            </span>
            <span className="child-crit-reviews-chevron" aria-hidden="true">
              {open ? '▾' : '▴'}
            </span>
          </Button>
          {open && !isMobile ? (
            <div
              className="child-crit-reviews-list"
              role="region"
              aria-label={head}
            >
              <div className="child-crit-reviews-header">
                <h2>{head}</h2>
              </div>
              {items}
            </div>
          ) : null}
        </div>
      )}
      {/* The sheet would cover the fullscreen review. */}
      {open && isMobile && crit === null ? (
        <MobileSheet
          label={head}
          className="child-crit-reviews-sheet"
          focusContainer
          onClose={() => {
            setOpen(false)
          }}
        >
          <div className="child-crit-reviews-header">
            <h2>{head}</h2>
            <Button
              type="button"
              variant="plain"
              className="child-crit-reviews-close"
              aria-label="Close"
              onClick={() => {
                setOpen(false)
              }}
            >
              <X className="size-5" aria-hidden="true" />
            </Button>
          </div>
          {items}
        </MobileSheet>
      ) : null}
      {crit === null
        ? null
        : createPortal(
            <WebUiPane
              name="crit"
              url={crit.url}
              exposedUrl={crit.exposedUrl}
              size={isMobile ? 'phone' : 'desktop'}
              defaultFullscreen
              closeOnExitFullscreen
              onClose={() => {
                setCrit(null)
              }}
            />,
            // The app's button styles apply only inside the shell.
            document.querySelector('.agent-watch-shell') ?? document.body,
          )}
    </>
  )
}

// Longest waiting first; each elapsedSeconds is relative to its own feed update.
function pendingReviews(
  sessions: readonly Session[],
  ancestorId: string,
  elapsedStore: SessionElapsedStore | null,
) {
  const waitingSince = ({ id, elapsedSeconds }: Session) =>
    (elapsedStore?.getStartedAt(id) ?? 0) - elapsedSeconds * 1_000
  return sessions
    .flatMap((session) => {
      if (!session.ancestorSessionIds.includes(ancestorId)) return []
      const url = getPendingCritReviewUrl(session)
      if (url === null) return []
      const exposedUrl = session.webUis?.find(
        (webUi) => webUi.name === 'crit' && webUi.url === url,
      )?.exposedUrl
      return [{ session, target: { url, exposedUrl: exposedUrl ?? null } }]
    })
    .sort(
      (left, right) =>
        waitingSince(left.session) - waitingSince(right.session) ||
        left.session.id.localeCompare(right.session.id, 'en'),
    )
}

function WaitingSince({ session }: { session: Session }) {
  const startedAt = useSessionElapsedStartedAt(session.id)
  const seconds =
    session.elapsedSeconds + useLiveElapsedOffsetSeconds(startedAt)
  const minutes = Math.max(1, Math.floor(seconds / 60))
  const duration =
    minutes < 60
      ? `${String(minutes)} 分`
      : `${String(Math.floor(minutes / 60))} 時間`
  return (
    <div className="child-crit-review-wait">{duration}前から待っています。</div>
  )
}
