import '#components/persistent-work-type-status.css'

import { Popover } from '@base-ui/react/popover'
import { Pin } from 'lucide-react'
import { useState } from 'react'

import { formatLastUsed } from '#components/format-last-used'
import { formatSessionLocalTime } from '#components/format-session-time'
import { MobileSheet } from '#components/mobile-sheet'
import type { WorkTypeStatus } from '#work-type-api'

type PersistentWorkTypeStatusProps = {
  status: WorkTypeStatus | null
  skillModifiedAt?: string | null
  isMobile?: boolean
  open?: boolean
  onOpenChange?: (open: boolean) => void
  presentation?: 'trigger' | 'card'
  workType?: string | null
  cardHeading?: string
  isMobileSheet?: boolean
  isWorkTypeMenu?: boolean
}

type VisiblePersistentWorkTypeStatus = WorkTypeStatus & {
  work_type: string
  status: 'applied' | 'pending' | 'delivering' | 'error'
}

export function isVisiblePersistentWorkTypeStatus(
  status: WorkTypeStatus | null,
): status is VisiblePersistentWorkTypeStatus {
  return (
    status !== null &&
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

function triggerStatusDescription(status: WorkTypeStatus) {
  switch (status.status) {
    case 'applied':
      return null
    case 'pending':
      return '· update pending'
    case 'delivering':
      return `· delivering ${String(status.delivery_next_part ?? 1)}/${String(status.delivery_parts ?? 1)}`
    case 'error':
      return '· injection failed'
    case 'not_persistent':
    case 'ending':
    case 'unsupported_engine':
      return null
  }
}

function cardStatus(status: WorkTypeStatus | null) {
  if (status === null) return null
  switch (status.status) {
    case 'applied':
      return { label: 'Latest injected', className: 'is-applied' }
    case 'pending':
      return {
        label: 'Waiting for the next hook',
        className: 'is-pending',
      }
    case 'delivering':
      return {
        label: `Delivering ${String(status.delivery_next_part ?? 1)}/${String(status.delivery_parts ?? 1)}`,
        className: 'is-delivering',
      }
    case 'error':
      return { label: 'Injection failed', className: 'is-error' }
    case 'not_persistent':
    case 'ending':
    case 'unsupported_engine':
      return null
  }
}

function WorkTypeStatusTriggerContent({
  workType,
  description,
  statusClass,
}: {
  workType: string
  description: string | null
  statusClass: string
}) {
  return (
    <>
      <Pin aria-hidden="true" size={11} />
      <span>{workType}</span>
      {description === null ? null : (
        <span className={`persistent-work-type-trigger-state${statusClass}`}>
          {description}
        </span>
      )}
    </>
  )
}

function WorkTypeStatusCard({
  status,
  skillModifiedAt,
  workType,
  heading,
  isMobileSheet,
  isWorkTypeMenu,
}: {
  status: WorkTypeStatus | null
  skillModifiedAt: string | null
  workType: string | null
  heading: string
  isMobileSheet: boolean
  isWorkTypeMenu: boolean
}) {
  const name = status?.work_type ?? workType
  const currentSkillPath = status?.current_skill_path ?? null
  const state = cardStatus(status)
  const injectedTime =
    status?.injected_at === null || status === null
      ? null
      : formatSessionLocalTime(status.injected_at)
  const injectedRelativeTime =
    status?.injected_at === null || status === null
      ? null
      : formatLastUsed(status.injected_at, new Date())
  const injectedVersion = status?.version_in_context ?? null
  const injectedValue =
    injectedVersion === null && injectedTime === null
      ? null
      : `${shortVersion(injectedVersion)} · ${injectedTime ?? 'Unknown'}${injectedRelativeTime === null ? '' : ` (${injectedRelativeTime})`}`
  const latestVersion = status?.current_skill_version ?? null
  const changedAt =
    skillModifiedAt === null ? null : formatSessionLocalTime(skillModifiedAt)
  return (
    <div
      className={`persistent-work-type-card-content${isMobileSheet ? ' is-mobile-sheet' : ''}${isWorkTypeMenu ? ' is-work-type-menu' : ''}`}
    >
      <h2 className="persistent-work-type-card-title">{heading}</h2>
      {name === null ? (
        <p className="persistent-work-type-card-empty">
          No role. Pick a work type to give this session one.
        </p>
      ) : (
        <>
          <div className="persistent-work-type-card-name-row">
            <strong>{name}</strong>
            {status?.persistent === true ? (
              <span className="persistent-work-type-card-badge">
                <Pin aria-hidden="true" size={11} />
                persistent
              </span>
            ) : null}
          </div>
          {state === null ? null : (
            <div
              className={`persistent-work-type-card-state ${state.className}`}
            >
              <span aria-hidden="true" />
              <span>{state.label}</span>
            </div>
          )}
          {status?.error == null ? null : (
            <p className="persistent-work-type-card-error">{status.error}</p>
          )}
          <dl className="persistent-work-type-card-fields">
            {currentSkillPath === null ? null : (
              <div className="persistent-work-type-card-field">
                <dt>Skill</dt>
                <dd>{currentSkillPath}</dd>
              </div>
            )}
            {injectedValue === null ? null : (
              <div className="persistent-work-type-card-field">
                <dt>Injected</dt>
                <dd>{injectedValue}</dd>
              </div>
            )}
            {status?.status !== 'pending' &&
            status?.status !== 'delivering' ? null : latestVersion ===
              null ? null : (
              <div className="persistent-work-type-card-field">
                <dt>Latest</dt>
                <dd>
                  {`${shortVersion(latestVersion)}${changedAt === null ? '' : ` · changed ${changedAt}`}`}
                </dd>
              </div>
            )}
          </dl>
        </>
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
  presentation = 'trigger',
  workType = null,
  cardHeading = 'Role',
  isMobileSheet = false,
  isWorkTypeMenu = false,
}: PersistentWorkTypeStatusProps) {
  const [localOpen, setLocalOpen] = useState(false)
  const isOpen = open ?? localOpen
  const setOpen = (nextOpen: boolean) => {
    if (open === undefined) setLocalOpen(nextOpen)
    onOpenChange?.(nextOpen)
  }
  if (presentation === 'card') {
    return (
      <WorkTypeStatusCard
        status={status}
        skillModifiedAt={skillModifiedAt}
        workType={workType}
        heading={cardHeading}
        isMobileSheet={isMobileSheet}
        isWorkTypeMenu={isWorkTypeMenu}
      />
    )
  }
  if (!isVisiblePersistentWorkTypeStatus(status)) return null

  const description = triggerStatusDescription(status)
  const statusClass = description === null ? '' : ` is-${status.status}`

  if (isMobile) {
    return (
      <>
        <button
          aria-expanded={isOpen}
          aria-haspopup="dialog"
          className="persistent-work-type-trigger"
          type="button"
          onClick={() => {
            setOpen(!isOpen)
          }}
        >
          <WorkTypeStatusTriggerContent
            workType={status.work_type}
            description={description}
            statusClass={statusClass}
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
              workType={status.work_type}
              heading={cardHeading}
              isMobileSheet
            />
          </MobileSheet>
        ) : null}
      </>
    )
  }

  return (
    <Popover.Root open={isOpen} onOpenChange={setOpen} modal={false}>
      <Popover.Trigger className="persistent-work-type-trigger" type="button">
        <WorkTypeStatusTriggerContent
          workType={status.work_type}
          description={description}
          statusClass={statusClass}
        />
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Positioner side="top" align="start" sideOffset={8}>
          <Popover.Popup className="persistent-work-type-card">
            <WorkTypeStatusCard
              status={status}
              skillModifiedAt={skillModifiedAt}
              workType={status.work_type}
              heading={cardHeading}
              isMobileSheet={false}
            />
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  )
}
