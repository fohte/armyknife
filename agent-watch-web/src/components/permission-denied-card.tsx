import '#components/conversation-card.css'
import '#components/permission-card.css'
import '#components/permission-denied-card.css'

import { Button } from '@fohte/ui/button'
import { Check } from 'lucide-react'
import { type ReactNode, useState } from 'react'

import type { PendingPermissionActionState } from '#components/permission-card'
import { formatPermissionCommand } from '#components/permission-command'
import { SyntaxCodeBlock } from '#components/syntax-code-block'
import type { ChatItem } from '#types'

type PermissionDeniedCardProps = {
  message: Extract<ChatItem, { type: 'permission_denied' }>
  canRetry: boolean
  actionsReady: boolean
  pendingAction: PendingPermissionActionState
  canDismiss: boolean
  onRetry: () => void
  onDismiss: () => void
  defaultOpen?: boolean
}

export function PermissionDeniedCard({
  message,
  canRetry,
  actionsReady,
  pendingAction,
  canDismiss,
  onRetry,
  onDismiss,
  defaultOpen = false,
}: PermissionDeniedCardProps) {
  const retryAction = pendingAction?.action === 'retry' ? pendingAction : null
  const approved = message.resolution === 'approved' || message.resolved
  if (message.resolution === 'dismissed') {
    return (
      <CollapsedDenial
        className="chat-permission-denied-card--dismissed"
        label="Operation denied · Dismissed"
        target={message.command ?? message.tool}
        defaultOpen={defaultOpen}
      >
        <h2>Operation denied</h2>
        <PermissionDeniedDetails message={message} />
      </CollapsedDenial>
    )
  }
  // The user cannot approve a denial without a verdict, so a resolved one means Claude's retry succeeded.
  if (approved && !message.retryable) {
    return (
      <CollapsedDenial
        className="chat-permission-denied-card--retried"
        icon={<Check aria-hidden="true" size={12} strokeWidth={2.5} />}
        label="Not reviewed · Retried by Claude"
        target={message.command ?? message.tool}
        defaultOpen={defaultOpen}
      >
        <h2>Claude retried this call and it succeeded</h2>
        <p>
          Auto mode did not review the first call, so it did not run. It was not
          judged unsafe. No action is needed.
        </p>
        <p className="permission-tool">{message.tool}</p>
        <pre className="syntax-code-block permission-denied-input permission-denied-summary">
          {message.command === undefined
            ? message.inputSummary
            : formatPermissionCommand(message.command)}
        </pre>
        {message.reason === null || message.reason === '' ? null : (
          <p className="permission-denied-reason">Reason: {message.reason}</p>
        )}
      </CollapsedDenial>
    )
  }
  return (
    <article className="chat-permission-card chat-permission-denied-card">
      <h2>{approved ? 'Retry approved' : 'Operation denied'}</h2>
      <PermissionDeniedDetails message={message} />
      {!message.retryable ? (
        <p className="permission-denied-unavailable" role="status">
          Auto mode did not review this call. For example, a hook may have
          changed another call in the same response. This call was not judged
          unsafe, and Claude will retry it automatically. No action is needed.
        </p>
      ) : approved ? (
        <p className="permission-denied-complete" role="status">
          The one-time retry instruction was sent.
        </p>
      ) : null}
      {!message.resolved ? (
        <div className="permission-actions">
          {message.retryable && canRetry ? (
            <Button
              type="button"
              variant="plain"
              className="aw-button--primary"
              disabled={!actionsReady || pendingAction !== null}
              aria-busy={retryAction?.status === 'sending'}
              onClick={() => {
                onRetry()
              }}
            >
              {retryAction?.status === 'sending'
                ? 'Sending…'
                : 'Allow and retry'}
            </Button>
          ) : null}
          <DismissButton
            canDismiss={canDismiss}
            pending={pendingAction}
            onDismiss={onDismiss}
          />
        </div>
      ) : null}
      {!message.resolved && retryAction?.status === 'sent' ? (
        <p className="permission-denied-sent" role="status">
          Retry instruction sent.
        </p>
      ) : null}
    </article>
  )
}

function CollapsedDenial({
  className,
  icon,
  label,
  target,
  defaultOpen,
  children,
}: {
  className: string
  icon?: ReactNode
  label: string
  target: string
  defaultOpen: boolean
  children: ReactNode
}) {
  const [expanded, setExpanded] = useState(defaultOpen)
  return (
    <article
      className={`chat-permission-card chat-permission-denied-card ${className}`}
    >
      <details
        open={expanded}
        onToggle={(event) => {
          setExpanded(event.currentTarget.open)
        }}
      >
        <summary>
          {icon}
          <span>{label} </span>
          <code>{target}</code>{' '}
          <span className="permission-denied-chevron" aria-hidden="true">
            ▸
          </span>
        </summary>
        <div className="permission-denied-details">{children}</div>
      </details>
    </article>
  )
}

function PermissionDeniedDetails({
  message,
}: {
  message: Extract<ChatItem, { type: 'permission_denied' }>
}) {
  return (
    <>
      <p className="permission-tool">{message.tool}</p>
      {message.command === undefined ? (
        <pre className="syntax-code-block permission-command permission-denied-input permission-denied-summary">
          {message.inputSummary}
        </pre>
      ) : (
        <SyntaxCodeBlock
          className="permission-command permission-denied-input"
          code={message.command}
          displayCode={formatPermissionCommand(message.command)}
          language="bash"
          copyable
        />
      )}
      {message.reason === null ? null : (
        <p className="permission-denied-reason">{message.reason}</p>
      )}
    </>
  )
}

function DismissButton({
  canDismiss,
  pending,
  onDismiss,
}: {
  canDismiss: boolean
  pending: PendingPermissionActionState
  onDismiss: () => void
}) {
  const dismissAction = pending?.action === 'dismiss' ? pending : null
  return (
    <Button
      type="button"
      variant="plain"
      disabled={!canDismiss || pending !== null}
      aria-busy={dismissAction?.status === 'sending'}
      onClick={() => {
        onDismiss()
      }}
    >
      {dismissAction?.status === 'sending' ? 'Dismissing…' : 'Dismiss'}
    </Button>
  )
}
