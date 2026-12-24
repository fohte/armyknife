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
  onLater,
  onCloseSession,
  onOpenActions,
}: {
  groups: readonly InboxItemGroup[]
  selectedId: string | null
  // The key of the selected item.
  selectedGroupId: string | null
  onSelect: (id: string, groupId?: string | null) => void
  isMobile: boolean
  groupByProject?: boolean
  onLater?: ((id: string) => void) | undefined
  onCloseSession?: ((id: string) => void) | undefined
  onOpenActions?: ((session: Session, closable: boolean) => void) | undefined
}) {
  const renderList = (items: readonly InboxItem[]) => (
    <ul className="session-list inbox-item-list">
      {items.map((item) => (
        <InboxSessionListItem
          key={item.key}
          item={item}
          session={item.session}
          selectedId={selectedId}
          selectedGroupId={selectedGroupId}
          rowGroupId={item.key}
          onSelect={onSelect}
          isMobile={isMobile}
          onLater={onLater}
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
            <span className="inbox-item-group-count">{items.length}</span>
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
