import '#components/command-result.css'

import { Ban, Check, X } from 'lucide-react'
import { useState } from 'react'

import type { CommandResultData } from '#components/command-result-message'

const STATUSES = {
  succeeded: { Icon: Check, label: () => 'Ran' },
  failed: { Icon: X, label: (exitCode?: number) => `Exit ${String(exitCode)}` },
  cancelled: { Icon: Ban, label: () => 'Cancelled' },
  timedOut: { Icon: X, label: () => 'Timed out' },
}

/** The result of a command, in place of the message that reports it. */
export function CommandResult({
  result,
  time,
  dateTime,
  isMobile = false,
  defaultLinesOpen = false,
}: {
  result: CommandResultData
  time?: string
  dateTime?: string | undefined
  isMobile?: boolean
  defaultLinesOpen?: boolean
}) {
  const [linesOpen, setLinesOpen] = useState(defaultLinesOpen)
  const [firstLine, ...otherLines] = result.command.split('\n')
  const { Icon, label } = STATUSES[result.status]
  return (
    <section
      className="command-result"
      aria-label="Command result"
      data-status={result.status}
      data-mobile={isMobile ? 'true' : undefined}
    >
      <div className="command-result-header">
        <div className="command-result-heading">
          <Icon size={13} aria-hidden="true" />
          <span className="command-result-status">
            {label(result.exitCode)}
          </span>
          <code className="command-result-command">{firstLine}</code>
          {otherLines.length === 0 ? null : (
            <button
              type="button"
              className="command-result-more"
              aria-expanded={linesOpen}
              onClick={() => {
                setLinesOpen((open) => !open)
              }}
            >
              {linesOpen
                ? 'Hide lines'
                : `+${String(otherLines.length)} ${otherLines.length === 1 ? 'line' : 'lines'}`}
            </button>
          )}
          {time === undefined ? null : (
            <time className="command-result-time" dateTime={dateTime}>
              {time}
            </time>
          )}
        </div>
        {linesOpen ? (
          <div className="command-result-lines">{result.command}</div>
        ) : null}
      </div>
      <pre
        className="command-result-output"
        aria-label="Output"
        // So that it can be scrolled with the keyboard. A phone opens the message
        // actions on a tap, which skips focusable elements.
        tabIndex={isMobile ? undefined : 0}
      >
        <span className="command-result-cwd">{result.cwd}</span>
        {`\n${result.output}`}
      </pre>
    </section>
  )
}
