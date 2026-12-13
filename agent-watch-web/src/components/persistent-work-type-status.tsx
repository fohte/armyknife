import '#components/persistent-work-type-status.css'

import { Popover } from '@base-ui/react/popover'
import { Pin } from 'lucide-react'
import { useState } from 'react'

import { MobileSheet } from '#components/mobile-sheet'
import type { WorkTypeStatus } from '#work-type-api'

type PersistentWorkTypeStatusProps = {
  status: WorkTypeStatus | null
  skillModifiedAt?: string | null
  isMobile?: boolean
  open?: boolean
  onOpenChange?: (open: boolean) => void
}

function isVisibleStatus(status: WorkTypeStatus) {
  return (
    status.work_type !== null &&
    (status.status === 'applied' ||
      status.status === 'pending' ||
      status.status === 'delivering' ||
      status.status === 'error')
  )
}

function shortVersion(version: string | null) {
  return version?.slice(0, 7) ?? 'Unknown'
}

function injectedTime(value: string | null) {
  if (value === null) return 'Not injected yet'
  const date = new Date(value)
  if (Number.isNaN(date.getTime())) return value
  return new Intl.DateTimeFormat(undefined, {
    dateStyle: 'medium',
    timeStyle: 'short',
  }).format(date)
}

function changedTime(value: string | null) {
  if (value === null) return null
  const date = new Date(value)
  if (Number.isNaN(date.getTime())) return value
  return new Intl.DateTimeFormat(undefined, { timeStyle: 'short' }).format(date)
}

function statusDescription(status: WorkTypeStatus) {
  switch (status.status) {
    case 'applied':
      return null
    case 'pending':
      return 'Update pending'
    case 'delivering':
      return `Delivering ${String(status.delivery_next_part ?? 1)}/${String(status.delivery_parts ?? 1)}`
    case 'error':
      return 'Injection failed'
    case 'not_persistent':
    case 'ending':
    case 'unsupported_engine':
      return null
  }
}

function cardStatusDescription(status: WorkTypeStatus) {
  return status.status === 'applied' ? 'Synced' : statusDescription(status)
}

function WorkTypeStatusTriggerContent({
  workType,
  description,
}: {
  workType: string
  description: string | null
}) {
  return (
    <>
      <Pin aria-hidden="true" size={13} />
      <span>{workType}</span>
      {description === null ? null : (
        <span className="persistent-work-type-trigger-state">
          {description}
        </span>
      )}
    </>
  )
}

function WorkTypeStatusCard({
  status,
  skillModifiedAt,
}: {
  status: WorkTypeStatus
  skillModifiedAt: string | null
}) {
  const description = cardStatusDescription(status)
  return (
    <div className="persistent-work-type-card-content">
      <div className="persistent-work-type-card-heading">
        <Pin aria-hidden="true" size={15} />
        <strong>{status.work_type}</strong>
      </div>
      <p className="persistent-work-type-card-state">{description}</p>
      {status.persistent === true ? (
        <p className="persistent-work-type-card-detail">Persistent role</p>
      ) : null}
      {status.current_skill_path === null ? null : (
        <div className="persistent-work-type-card-field">
          <span>Skill</span>
          <code>{status.current_skill_path}</code>
        </div>
      )}
      {status.current_skill_version === null ? null : (
        <div className="persistent-work-type-card-field">
          <span>
            {status.status === 'pending' ? 'Latest version' : 'Version'}
          </span>
          <code>{shortVersion(status.current_skill_version)}</code>
        </div>
      )}
      {status.status !== 'pending' || skillModifiedAt === null ? null : (
        <div className="persistent-work-type-card-field">
          <span>Changed</span>
          <span>{changedTime(skillModifiedAt)}</span>
        </div>
      )}
      {status.version_in_context === null ? null : (
        <div className="persistent-work-type-card-field">
          <span>Injected version</span>
          <code>{shortVersion(status.version_in_context)}</code>
        </div>
      )}
      <div className="persistent-work-type-card-field">
        <span>Last injected</span>
        <span>{injectedTime(status.injected_at)}</span>
      </div>
      {status.error === null ? null : (
        <p className="persistent-work-type-card-error" role="alert">
          {status.error}
        </p>
      )}
    </div>
  )
}

export function PersistentWorkTypeStatus({
  status,
  skillModifiedAt = null,
  isMobile = false,
  open,
  onOpenChange,
}: PersistentWorkTypeStatusProps) {
  const [localOpen, setLocalOpen] = useState(false)
  const isOpen = open ?? localOpen
  const setOpen = (nextOpen: boolean) => {
    if (open === undefined) setLocalOpen(nextOpen)
    onOpenChange?.(nextOpen)
  }
  if (status === null || !isVisibleStatus(status)) return null

  const description = statusDescription(status)
  const statusClass =
    status.status === 'pending' || status.status === 'delivering'
      ? ' is-pending'
      : status.status === 'error'
        ? ' is-error'
        : ''

  if (isMobile) {
    return (
      <>
        <button
          aria-expanded={isOpen}
          aria-haspopup="dialog"
          className={`persistent-work-type-trigger${statusClass}`}
          type="button"
          onClick={() => {
            setOpen(!isOpen)
          }}
        >
          <WorkTypeStatusTriggerContent
            workType={status.work_type}
            description={description}
          />
        </button>
        {isOpen ? (
          <MobileSheet
            className="persistent-work-type-mobile-sheet"
            label="Work type status"
            onClose={() => {
              setOpen(false)
            }}
            presentation="bottom"
            portal
          >
            <WorkTypeStatusCard
              status={status}
              skillModifiedAt={skillModifiedAt}
            />
          </MobileSheet>
        ) : null}
      </>
    )
  }

  return (
    <Popover.Root open={isOpen} onOpenChange={setOpen} modal={false}>
      <Popover.Trigger
        className={`persistent-work-type-trigger${statusClass}`}
        type="button"
      >
        <WorkTypeStatusTriggerContent
          workType={status.work_type}
          description={description}
        />
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Positioner side="top" align="start" sideOffset={8}>
          <Popover.Popup className="persistent-work-type-card">
            <WorkTypeStatusCard
              status={status}
              skillModifiedAt={skillModifiedAt}
            />
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  )
}
