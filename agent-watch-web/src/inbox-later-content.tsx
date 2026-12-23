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
} from '#until-done-presentation'

type LaterGroupTarget = ComponentProps<typeof LaterGroup>['target']

function sessionsByProject(sessions: readonly Session[]) {
  const projects = new Map<string, Session[]>()
  for (const session of sessions) {
    const projectSessions = projects.get(session.project) ?? []
    projectSessions.push(session)
    projects.set(session.project, projectSessions)
  }
  return Array.from(projects)
}

function laterGroupTarget(
  target: UntilDoneTarget,
  referenceCount: number,
): LaterGroupTarget {
  const reference = untilDoneTargetReference(target)
  const repository = untilDoneTargetRepository(target)
  const disambiguatedReference =
    referenceCount > 1 && repository !== null
      ? `${reference} (${repository})`
      : reference

  return {
    kind:
      target.kind === 'github_pull_request'
        ? 'pr'
        : target.kind === 'github_issue'
          ? 'issue'
          : 'task',
    href: untilDoneTargetHref(target),
    reference: disambiguatedReference,
    title: target.title,
    state: target.condition === 'approved' ? 'Waiting for approval' : 'Waiting',
  }
}

export function InboxLaterContent({
  sessions,
  selectedId,
  selectedGroupId,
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
  selectedGroupId: string | null
  onSelect: (id: string, groupId?: string | null) => void
  isMobile: boolean
  groupByProject: boolean
  collapsedGroupIds: ReadonlySet<string>
  onToggleGroup: (groupId: string) => void
  onLater?: ((id: string) => void) | undefined
  onCloseSession?: ((id: string) => void) | undefined
  onOpenActions?: ((session: Session) => void) | undefined
}) {
  const { groups, regularLater } = separateLaterSessions(sessions)
  const selectedGroupIdForRows =
    selectedId === null
      ? null
      : (groups.find(
          (group) =>
            group.id === selectedGroupId &&
            group.sessions.some((session) => session.id === selectedId),
        )?.id ??
        groups.find(
          (group) =>
            !collapsedGroupIds.has(group.id) &&
            group.sessions.some((session) => session.id === selectedId),
        )?.id ??
        null)
  // Counted by target, so that two groups of one pull request do not count twice.
  const targetIdsByReference = new Map<string, Set<string>>()
  for (const { target } of groups) {
    const reference = untilDoneTargetReference(target)
    const targetIds = targetIdsByReference.get(reference) ?? new Set<string>()
    targetIdsByReference.set(reference, targetIds.add(target.id))
  }

  return (
    <>
      {groups.map((group) => {
        const renderSessionItems = (sessions: readonly Session[]) =>
          sessions.map((session) => (
            <InboxSessionListItem
              key={session.id}
              session={session}
              selectedId={selectedId}
              selectedGroupId={selectedGroupIdForRows}
              rowGroupId={group.id}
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
            target={laterGroupTarget(
              group.target,
              targetIdsByReference.get(untilDoneTargetReference(group.target))
                ?.size ?? 1,
            )}
            sessionCount={`${String(group.sessions.length)} session${group.sessions.length === 1 ? '' : 's'}`}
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
