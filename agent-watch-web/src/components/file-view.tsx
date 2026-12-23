import '#components/file-view.css'

import { type CSSProperties, useEffect, useMemo, useRef, useState } from 'react'
import type { ThemedToken } from 'shiki/types'

import { FileMissingNotice } from '#components/file-missing-notice'
import { WithoutMarkdownCommands } from '#components/markdown-command-context'
import { MarkdownMessage } from '#components/markdown-message'
import { ReferencesAsWritten } from '#components/markdown-reference-links'
import { ReferenceIcon } from '#components/reference-icon'
import { useHighlightedCode } from '#components/use-highlighted-code'
import {
  type FileReference,
  type LineRange,
  linesAround,
  splitFileLines,
} from '#file-reference'
import { cn } from '#lib/utils'
import type { ReferenceEntry } from '#reference-store'

const MAX_HIGHLIGHTED_BYTES = 200 * 1024

// How many lines an excerpt shows on each side of the referenced ones.
const EXCERPT_CONTEXT = 3
// A reference can name any number of lines, and no screen shows more than these.
const MAX_PENDING_LINES = 100

// The gray lines shown while a file loads, repeated for a longer excerpt.
const loadingLineStyles: CSSProperties[] = [
  { width: '58%' },
  { width: '50%', marginLeft: 20 },
  { width: '34%', marginLeft: 40 },
  { width: '44%', marginLeft: 40 },
  { width: '52%', marginLeft: 40 },
  { width: '8%', marginLeft: 20 },
  { width: '4%' },
  { width: '0%' },
  { width: '62%' },
]

const expandIconPath = 'M15 3h6v6M9 21H3v-6M21 3l-7 7M3 21l7-7'
const closeIconPath = 'M18 6 6 18M6 6l12 12'

export type FileViewProps = {
  // The excerpt under a message, or the whole file over the conversation.
  form: 'inline' | 'overlay'
  reference: FileReference
  content: ReferenceEntry<string> | undefined
  mobile?: boolean | undefined
  onClose: () => void
  onOpenWhole?: (() => void) | undefined
  // Where the whole file is scrolled to when it appears.
  defaultScroll?: 'target' | 'end' | undefined
}

function describeLines({ start, end }: LineRange, short = false) {
  if (start === end) return `line ${String(start)}`
  const range = `${String(start)}–${String(end)}`
  return short ? range : `lines ${range}`
}

function findTarget(body: HTMLElement) {
  return body.querySelector<HTMLElement>('[data-file-target]')
}

// Centers the referenced lines, or starts at their top if they do not fit.
function scrollToTarget(body: HTMLElement) {
  const target = findTarget(body)
  if (target === null) return
  body.scrollTop =
    target.offsetTop -
    Math.max(0, (body.clientHeight - target.offsetHeight) / 2)
}

// Where the referenced lines are once they are out of sight.
function targetDirection(body: HTMLElement) {
  const target = findTarget(body)
  if (target === null) return null
  if (target.offsetTop + target.offsetHeight <= body.scrollTop) return 'up'
  return target.offsetTop >= body.scrollTop + body.clientHeight ? 'down' : null
}

function codeRows(
  content: string,
  lines: LineRange | null,
  form: FileViewProps['form'],
  tokens: ThemedToken[][] | undefined,
) {
  const fileLines = splitFileLines(content)
  const shown =
    form === 'inline'
      ? linesAround(fileLines.length, lines, EXCERPT_CONTEXT)
      : { start: 1, end: fileLines.length }
  const rows = fileLines
    .slice(shown.start - 1, shown.end)
    .map((line, index) => {
      const number = shown.start + index
      return (
        <div className="file-view-row" key={number}>
          <span className="file-view-number">{number}</span>
          <span>
            {tokens?.[number - 1]?.map((token) => (
              <span
                key={token.offset}
                style={
                  token.color === undefined ? undefined : { color: token.color }
                }
              >
                {token.content}
              </span>
            )) ?? line}
          </span>
        </div>
      )
    })
  if (lines === null) return rows
  const from = Math.max(0, lines.start - shown.start)
  const to = Math.max(from, lines.end - shown.start + 1)
  const target = rows.slice(from, to)
  if (target.length === 0) return rows
  return [
    ...rows.slice(0, from),
    <div key="target" data-file-target="">
      {target}
    </div>,
    ...rows.slice(to),
  ]
}

// Stands in for a file whose content has not arrived, as tall as the excerpt
// will be.
function PendingContent({
  failed,
  lines,
}: {
  failed: boolean
  lines: LineRange | null
}) {
  // The length of the file is not known yet.
  const { start, end } = linesAround(
    Number.POSITIVE_INFINITY,
    lines,
    EXCERPT_CONTEXT,
  )
  const count = Math.min(end - start + 1, MAX_PENDING_LINES)
  const style: CSSProperties & { '--file-view-lines': number } = {
    '--file-view-lines': count,
  }
  // One element for both states, so that a screen reader announces the failure.
  return (
    <div
      className={cn(
        'file-view-pending',
        failed ? 'file-view-message' : 'file-view-loading',
      )}
      style={style}
      role="status"
      aria-label={failed ? undefined : 'Loading'}
    >
      {failed ? (
        <>
          <strong>Could not load the file</strong>
          <div>Close it and open it again to retry.</div>
        </>
      ) : (
        Array.from({ length: count }, (_, line) => (
          <div key={line}>
            <span style={loadingLineStyles[line % loadingLineStyles.length]} />
          </div>
        ))
      )}
    </div>
  )
}

export function FileView({
  form,
  reference,
  content,
  mobile = false,
  onClose,
  onOpenWhole,
  defaultScroll = 'target',
}: FileViewProps) {
  const [view, setView] = useState<'preview' | 'source'>('preview')
  const [away, setAway] = useState<'up' | 'down' | null>(null)
  const bodyRef = useRef<HTMLDivElement>(null)
  const inline = form === 'inline'
  const markdown = !inline && /\.(?:md|markdown)$/i.test(reference.path)
  const preview = markdown && view === 'preview'
  const text = content?.status === 'found' ? content.value : undefined
  const hasText = text !== undefined
  const highlightable = useMemo(
    () => text !== undefined && new Blob([text]).size <= MAX_HIGHLIGHTED_BYTES,
    [text],
  )
  // The whole file is tokenized, so that a string or a comment that spans lines
  // keeps its color in an excerpt.
  const tokens = useHighlightedCode(
    text ?? '',
    reference.path.split('.').at(-1) ?? '',
    highlightable && !preview,
  )?.tokens

  // Not a layout effect: the overlay opens its dialog in one, after this view's
  // own, and nothing inside a closed dialog has a size to scroll by.
  useEffect(() => {
    const body = bodyRef.current
    if (inline || !hasText || body === null) return
    if (defaultScroll === 'end') body.scrollTop = body.scrollHeight
    else scrollToTarget(body)
    setAway(targetDirection(body))
  }, [inline, hasText, preview, defaultScroll])

  const nameStart = reference.path.lastIndexOf('/') + 1
  const missing = content?.status === 'missing'

  return (
    <section
      className="file-view"
      aria-label={reference.path}
      data-form={form}
      data-mobile={mobile ? 'true' : undefined}
    >
      <header className="file-view-header">
        <div className="file-view-title">
          <span className="file-view-path">
            <span>{reference.path.slice(0, nameStart)}</span>
            <strong>{reference.path.slice(nameStart)}</strong>
          </span>
          {reference.lines === null || missing ? null : (
            <span className="file-view-lines">
              {describeLines(reference.lines, mobile)}
            </span>
          )}
        </div>
        {markdown && hasText ? (
          <div className="file-view-toggle" role="group" aria-label="View">
            <button
              type="button"
              aria-pressed={preview}
              onClick={() => {
                setView('preview')
              }}
            >
              Preview
            </button>
            <button
              type="button"
              aria-pressed={!preview}
              onClick={() => {
                setView('source')
              }}
            >
              Source
            </button>
          </div>
        ) : null}
        {inline ? (
          <button
            type="button"
            className="file-view-button"
            aria-label="Open the whole file"
            title="Open the whole file"
            onClick={onOpenWhole}
          >
            <ReferenceIcon path={expandIconPath} />
          </button>
        ) : null}
        <button
          type="button"
          className="file-view-button file-view-close"
          aria-label="Close"
          title={inline ? 'Close' : 'Close (Esc)'}
          onClick={onClose}
        >
          <ReferenceIcon path={closeIconPath} />
        </button>
      </header>
      {missing ? (
        <FileMissingNotice className="file-view-message" />
      ) : (
        <div
          className={cn(
            'file-view-body',
            hasText && (preview ? 'file-view-preview' : 'file-view-code'),
          )}
          data-status={content?.status ?? 'loading'}
          ref={bodyRef}
          onScroll={(event) => {
            setAway(targetDirection(event.currentTarget))
          }}
        >
          {text === undefined ? (
            <PendingContent
              failed={content?.status === 'failed'}
              lines={reference.lines}
            />
          ) : preview ? (
            <ReferencesAsWritten value>
              <WithoutMarkdownCommands>
                <MarkdownMessage
                  highlightedLines={reference.lines}
                  mobile={mobile}
                >
                  {text}
                </MarkdownMessage>
              </WithoutMarkdownCommands>
            </ReferencesAsWritten>
          ) : (
            codeRows(text, reference.lines, form, tokens)
          )}
        </div>
      )}
      {inline || away === null || reference.lines === null ? null : (
        <button
          type="button"
          className="file-view-jump"
          onClick={() => {
            if (bodyRef.current !== null) scrollToTarget(bodyRef.current)
          }}
        >
          Back to {describeLines(reference.lines)}
          <span aria-hidden="true">{away === 'up' ? '↑' : '↓'}</span>
        </button>
      )}
    </section>
  )
}
