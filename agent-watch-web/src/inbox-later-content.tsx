import { type ComponentProps, useState } from 'react'

import { InboxSessionList } from '#components/inbox-session-list'
import { LaterGroup } from '#components/later-group'
import { InboxSessionListItem } from '#inbox-session-list-item'
import type { Session, UntilDoneTarget } from '#types'
import {
  untilDoneTargetHref,
  untilDoneTargetReference,
  untilDoneTargetStateLabel,
} from '#until-done-presentation'

type LaterGroupItem = ComponentProps<typeof LaterGroup>['items'][number]

type LaterGroupData = {
  id: string
  targets: readonly UntilDoneTarget[]
  sessions: Session[]
}

function groupKey(targets: readonly UntilDoneTarget[]) {
  return JSON.stringify(
    targets.map((target) => `${target.kind}:${target.id}`).sort(),
  )
}

function laterGroupItem(target: UntilDoneTarget): LaterGroupItem {
  return {
    kind:
      target.kind === 'github_pull_request'
        ? 'pr'
        : target.kind === 'github_issue'
          ? 'issue'
          : 'task',
    href: untilDoneTargetHref(target),
    reference: untilDoneTargetReference(target),
    title: target.title,
    state: untilDoneTargetStateLabel(target),
    status:
      target.state === 'resolved'
        ? 'done'
        : target.state === 'failed'
          ? 'failed'
          : 'waiting',
  }
}

function sessionsByProject(sessions: readonly Session[]) {
  const projects = new Map<string, Session[]>()
  for (const session of sessions) {
    const projectSessions = projects.get(session.project) ?? []
    projectSessions.push(session)
    projects.set(session.project, projectSessions)
  }
  return Array.from(projects)
}

function separateWaitingGroups(sessions: readonly Session[]) {
  const groups = new Map<string, LaterGroupData>()
  const regularLater: Session[] = []

  for (const session of sessions) {
    const wait = session.untilDone
    if (wait?.waiting !== true || wait.targets.length === 0) {
      regularLater.push(session)
      continue
    }

    const id = groupKey(wait.targets)
    const group = groups.get(id) ?? {
      id,
      targets: wait.targets,
      sessions: [],
    }
    group.sessions.push(session)
    groups.set(id, group)
  }

  return { groups: Array.from(groups.values()), regularLater }
}

export function InboxLaterContent({
  sessions,
  selectedId,
  onSelect,
  isMobile,
  groupByProject,
  onLater,
  onCloseSession,
  onOpenActions,
}: {
  sessions: readonly Session[]
  selectedId: string | null
  onSelect: (id: string) => void
  isMobile: boolean
  groupByProject: boolean
  onLater?: ((id: string) => void) | undefined
  onCloseSession?: ((id: string) => void) | undefined
  onOpenActions?: ((session: Session) => void) | undefined
}) {
  const [collapsedGroups, setCollapsedGroups] = useState<ReadonlySet<string>>(
    () => new Set(),
  )
  const { groups, regularLater } = separateWaitingGroups(sessions)

  return (
    <>
      {groups.map((group) => {
        const waitingCount = group.targets.filter(
          (target) => target.state === 'waiting',
        ).length
        const hasFinishedTarget = group.targets.some(
          (target) => target.state !== 'waiting',
        )
        const leftCount =
          hasFinishedTarget && waitingCount > 0
            ? `${String(waitingCount)} left`
            : undefined
        const renderSessionItems = (sessions: readonly Session[]) =>
          sessions.map((session) => (
            <InboxSessionListItem
              key={session.id}
              session={session}
              selectedId={selectedId}
              onSelect={onSelect}
              isMobile={isMobile}
              onLater={onLater}
              onCloseSession={onCloseSession}
              onOpenActions={onOpenActions}
            />
          ))

        return (
          <LaterGroup
            key={group.id}
            items={group.targets.map(laterGroupItem)}
            sessionCount={`${String(group.sessions.length)} session${group.sessions.length === 1 ? '' : 's'}`}
            {...(leftCount === undefined ? {} : { leftCount })}
            open={!collapsedGroups.has(group.id)}
            size={isMobile ? 'phone' : 'desktop'}
            onToggle={() => {
              setCollapsedGroups((current) => {
                const next = new Set(current)
                if (next.has(group.id)) {
                  next.delete(group.id)
                } else {
                  next.add(group.id)
                }
                return next
              })
            }}
          >
            {groupByProject
              ? sessionsByProject(group.sessions).map(
                  ([project, projectSessions]) => (
                    <li className="later-group-project" key={project}>
                      <h3 className="inbox-project-heading">{project}</h3>
                      <ul className="session-list">
                        {renderSessionItems(projectSessions)}
                      </ul>
                    </li>
                  ),
                )
              : renderSessionItems(group.sessions)}
          </LaterGroup>
        )
      })}
      {regularLater.length > 0 ? (
        <InboxSessionList
          sessions={regularLater}
          selectedId={selectedId}
          onSelect={onSelect}
          isMobile={isMobile}
          groupByProject={groupByProject}
          className="later-session-list"
          onLater={onLater}
          onCloseSession={onCloseSession}
          onOpenActions={onOpenActions}
        />
      ) : null}
    </>
  )
}
