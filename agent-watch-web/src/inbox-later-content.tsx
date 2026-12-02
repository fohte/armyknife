import { type ComponentProps } from 'react'

import { InboxSessionList } from '#components/inbox-session-list'
import { LaterGroup } from '#components/later-group'
import { separateLaterSessions } from '#inbox-later-groups'
import { InboxSessionListItem } from '#inbox-session-list-item'
import type { Session, UntilDoneTarget } from '#types'
import {
  untilDoneTargetHref,
  untilDoneTargetReference,
  untilDoneTargetRepository,
  untilDoneTargetStateLabel,
} from '#until-done-presentation'

type LaterGroupItem = ComponentProps<typeof LaterGroup>['items'][number]

function sessionsByProject(sessions: readonly Session[]) {
  const projects = new Map<string, Session[]>()
  for (const session of sessions) {
    const projectSessions = projects.get(session.project) ?? []
    projectSessions.push(session)
    projects.set(session.project, projectSessions)
  }
  return Array.from(projects)
}

function laterGroupItems(
  targets: readonly UntilDoneTarget[],
): LaterGroupItem[] {
  const references = targets.map(untilDoneTargetReference)
  const referenceCounts = new Map<string, number>()
  for (const reference of references) {
    referenceCounts.set(reference, (referenceCounts.get(reference) ?? 0) + 1)
  }

  return targets.map((target, index) => {
    const reference = references[index] ?? untilDoneTargetReference(target)
    const repository = untilDoneTargetRepository(target)
    const disambiguatedReference =
      (referenceCounts.get(reference) ?? 0) > 1 && repository !== null
        ? `${reference} (${repository})`
        : reference

    return {
      id: target.id,
      kind:
        target.kind === 'github_pull_request'
          ? 'pr'
          : target.kind === 'github_issue'
            ? 'issue'
            : 'task',
      href: untilDoneTargetHref(target),
      reference: disambiguatedReference,
      title: target.title,
      state: untilDoneTargetStateLabel(target),
      status:
        target.state === 'resolved'
          ? 'done'
          : target.state === 'failed'
            ? 'failed'
            : 'waiting',
    }
  })
}

export function InboxLaterContent({
  sessions,
  selectedId,
  onSelect,
  isMobile,
  groupByProject,
  collapsedGroupIds,
  onToggleGroup,
  onLater,
  onCloseSession,
  onOpenActions,
}: {
  sessions: readonly Session[]
  selectedId: string | null
  onSelect: (id: string) => void
  isMobile: boolean
  groupByProject: boolean
  collapsedGroupIds: ReadonlySet<string>
  onToggleGroup: (groupId: string) => void
  onLater?: ((id: string) => void) | undefined
  onCloseSession?: ((id: string) => void) | undefined
  onOpenActions?: ((session: Session) => void) | undefined
}) {
  const { groups, regularLater } = separateLaterSessions(sessions)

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
            items={laterGroupItems(group.targets)}
            sessionCount={`${String(group.sessions.length)} session${group.sessions.length === 1 ? '' : 's'}`}
            {...(leftCount === undefined ? {} : { leftCount })}
            open={!collapsedGroupIds.has(group.id)}
            size={isMobile ? 'phone' : 'desktop'}
            onToggle={() => {
              onToggleGroup(group.id)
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
