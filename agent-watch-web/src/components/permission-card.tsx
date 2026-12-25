import '#components/conversation-card.css'
import '#components/permission-card.css'

import { Button } from '@fohte/ui/button'
import { useContext, useRef } from 'react'

import { OpenInTerminalAction } from '#components/open-in-terminal-action'
import { formatPermissionCommand } from '#components/permission-command'
import { SettledCardContext } from '#components/settled-card-context'
import { SyntaxCodeBlock } from '#components/syntax-code-block'
import { summarizeToolGroupItems, ToolSummary } from '#components/tool-summary'
import type { ChatItem, OpenInTerminalStatus, SessionActions } from '#types'

type PendingPermissionAction = {
  action: 'approve' | 'reject' | 'retry' | 'dismiss'
  status: 'sending' | 'sent'
  requestId: string
}

export type PendingPermissionActions = Readonly<
  Record<string, PendingPermissionAction>
>

export type PendingPermissionActionState = PendingPermissionAction | null

export type PermissionRequestIdentity = {
  requestId: string
}

type PermissionCardProps = {
  message: Extract<ChatItem, { type: 'permission' }>
  actions: SessionActions | null
  actionsReady: boolean
  pendingAction: PendingPermissionActionState
  openInTerminalStatus?: OpenInTerminalStatus
  isCodex: boolean
  onAction: (
    action: 'permission/approve' | 'permission/reject',
    permission: PermissionRequestIdentity,
  ) => void
  onOpenInTerminal: () => void
  // A title shown above the card, which names the request instead of the
  // card's heading and tool.
  titleAbove?: string
}

export function PermissionCard({
  message,
  actions,
  actionsReady,
  pendingAction,
  openInTerminalStatus = null,
  isCodex,
  onAction,
  onOpenInTerminal,
  titleAbove,
}: PermissionCardProps) {
  const canApprove =
    message.requestId !== undefined && actions?.permission?.approve === true
  const canReject =
    message.requestId !== undefined && actions?.permission?.reject === true
  const isSettled = useContext(SettledCardContext) !== null
  // A settled card keeps the buttons it had, and gains none.
  const offeredRef = useRef(false)
  if (!isSettled) offeredRef.current = canApprove || canReject
  const hasPermissionActions = offeredRef.current
  const matchingPendingAction = pendingAction
  const permissionIdentity =
    message.requestId === undefined ? null : { requestId: message.requestId }

  return (
    <article className="chat-permission-card">
      {titleAbove === undefined ? (
        <>
          <h2>Permission required</h2>
          <p className="permission-tool">{message.tool}</p>
        </>
      ) : null}
      {message.command === undefined ? (
        <p>{message.description}</p>
      ) : (
        <SyntaxCodeBlock
          className="permission-command"
          code={message.command}
          displayCode={formatPermissionCommand(message.command)}
          language="bash"
          copyable
        />
      )}
      {message.items === undefined || message.items.length === 0 ? null : (
        <div className="permission-tool-activity">
          <ToolSummary
            summary={summarizeToolGroupItems(message.items)}
            operations={message.items.flatMap((item) =>
              item.type === 'tool_use'
                ? [
                    {
                      tool: item.tool,
                      ...(item.target === undefined
                        ? {}
                        : { target: item.target }),
                      failed: item.failed,
                    },
                  ]
                : [],
            )}
            items={message.items}
            showOperationStatus={false}
          />
        </div>
      )}
      {hasPermissionActions ? (
        <div className="permission-actions">
          <Button
            type="button"
            variant="plain"
            className="aw-button--primary"
            disabled={
              isSettled ||
              !actionsReady ||
              !canApprove ||
              matchingPendingAction !== null
            }
            aria-busy={
              matchingPendingAction?.action === 'approve' &&
              matchingPendingAction.status === 'sending'
            }
            onClick={() => {
              if (permissionIdentity !== null) {
                onAction('permission/approve', permissionIdentity)
              }
            }}
          >
            {matchingPendingAction?.action === 'approve' &&
            matchingPendingAction.status === 'sending'
              ? 'Approving…'
              : 'Approve'}
          </Button>
          <Button
            type="button"
            variant="plain"
            className="aw-button--outline"
            disabled={
              isSettled ||
              !actionsReady ||
              !canReject ||
              matchingPendingAction !== null
            }
            aria-busy={
              matchingPendingAction?.action === 'reject' &&
              matchingPendingAction.status === 'sending'
            }
            onClick={() => {
              if (permissionIdentity !== null) {
                onAction('permission/reject', permissionIdentity)
              }
            }}
          >
            {matchingPendingAction?.action === 'reject' &&
            matchingPendingAction.status === 'sending'
              ? 'Rejecting…'
              : 'Reject'}
          </Button>
        </div>
      ) : !isSettled &&
        (isCodex || message.requestId === undefined) &&
        actions !== null ? (
        <div className="conversation-terminal-fallback">
          <span>Review this permission in terminal.</span>
          {actions.openInTerminal ? (
            <OpenInTerminalAction
              status={openInTerminalStatus}
              onClick={onOpenInTerminal}
              announce={false}
            />
          ) : null}
        </div>
      ) : null}
      {matchingPendingAction?.status === 'sent' ? (
        <p className="permission-action-status" role="status">
          {matchingPendingAction.action === 'approve'
            ? `Approval sent. Waiting for ${isCodex ? 'Codex' : 'Claude Code'}…`
            : `Rejection sent. Waiting for ${isCodex ? 'Codex' : 'Claude Code'}…`}
        </p>
      ) : null}
    </article>
  )
}
