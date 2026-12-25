import '#components/inbox-item-list.css'
import '#components/inbox-session-list.css'

import { entriesByProject } from '#entries-by-project'
import type { InboxItem, InboxItemGroup } from '#inbox-items'
import { InboxSessionListItem } from '#inbox-session-list-item'
import type { Session } from '#types'

export function InboxItemList({
  groups,
  selectedId,
  selectedGroupId,
  onSelect,
  isMobile,
  groupByProject = false,
  onCloseSession,
  onOpenActions,
  settled,
}: {
  // The settled item among the groups, and what its row says in place of its
  // kind.
  settled?: { key: string; label: string } | undefined
  groups: readonly InboxItemGroup[]
  selectedId: string | null
  // The key of the selected item.
  selectedGroupId: string | null
  onSelect: (id: string, groupId?: string | null) => void
  isMobile: boolean
  groupByProject?: boolean
  onCloseSession?: ((id: string) => void) | undefined
  onOpenActions?: ((session: Session) => void) | undefined
}) {
  const renderList = (items: readonly InboxItem[]) => (
    <ul className="session-list inbox-item-list">
      {items.map((item) => (
        <InboxSessionListItem
          key={item.key}
          item={item}
          session={item.session}
          settledLabel={item.key === settled?.key ? settled.label : undefined}
          selectedId={selectedId}
          selectedGroupId={selectedGroupId}
          rowGroupId={item.key}
          onSelect={onSelect}
          isMobile={isMobile}
          onCloseSession={onCloseSession}
          onOpenActions={onOpenActions}
        />
      ))}
    </ul>
  )

  return (
    <>
      {groups.map(({ name, items }) => (
        <section className="inbox-item-group" aria-label={name} key={name}>
          <h2 className="inbox-item-group-heading">
            <span>{name}</span>
            <span className="inbox-item-group-count">
              {items.filter(({ key }) => key !== settled?.key).length}
            </span>
          </h2>
          {groupByProject
            ? entriesByProject(items, (item) => item.session.project).map(
                ([project, projectItems]) => (
                  <div key={project}>
                    <h3 className="inbox-project-heading">{project}</h3>
                    {renderList(projectItems)}
                  </div>
                ),
              )
            : renderList(items)}
        </section>
      ))}
    </>
  )
}
