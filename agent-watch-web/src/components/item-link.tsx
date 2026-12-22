import '#components/item-link.css'

import { type ReactNode, useContext } from 'react'

import {
  issueStates,
  pullRequestStates,
  taskCardIcon,
  taskStates,
  unknownGithubState,
  unknownTaskState,
} from '#components/item-reference-state'
import type { Reference } from '#components/markdown-references'
import type { ReferenceCardContent } from '#components/reference-card'
import type { ReferenceState } from '#components/reference-icon'
import { ReferenceLink } from '#components/reference-link'
import { type ReferenceStore, useReference } from '#reference-store'
import {
  type ReferencedGithubItem,
  ReferencedItemsContext,
  type ReferencedTask,
} from '#referenced-items'

export type ItemLinkProps = {
  reference: Exclude<Reference, { kind: 'session' }>
  children: ReactNode
  // 'written' keeps the characters, as in code. 'number' puts the state icon
  // before the reference, and 'title' also puts the title after it.
  display: 'written' | 'number' | 'title'
  sheet?: boolean | undefined
  open?: boolean | undefined
}

// What a link shows of an item, with its details or without them.
type ItemView = {
  state: ReferenceState
  card: Pick<ReferenceCardContent, 'icon' | 'side' | 'title' | 'meta' | 'body'>
}

function Labels({ labels }: { labels: readonly string[] }) {
  return (
    <div className="item-link-labels">
      {labels.map((label) => (
        <span key={label}>{label}</span>
      ))}
    </div>
  )
}

function describeTask(task: ReferencedTask): ItemView {
  return {
    state: taskStates[task.state],
    card: {
      icon: taskCardIcon,
      title: task.title,
      meta: task.priority === null ? undefined : `P${String(task.priority)}`,
      body:
        task.labels.length === 0 ? undefined : <Labels labels={task.labels} />,
    },
  }
}

function describeGithubItem(item: ReferencedGithubItem): ItemView {
  return item.kind === 'issue'
    ? {
        state: issueStates[item.state],
        card: {
          icon: issueStates.open.icon,
          side: 'Issue',
          title: item.title,
        },
      }
    : {
        state: pullRequestStates[item.state],
        card: {
          icon: pullRequestStates.open.icon,
          side: 'Pull request',
          title: item.title,
        },
      }
}

export function ItemLink(props: ItemLinkProps) {
  const items = useContext(ReferencedItemsContext)
  const { reference } = props
  return reference.kind === 'task' ? (
    <StoredItemLink
      {...props}
      store={items?.tasks}
      itemKey={reference.number}
      href={`https://tq.fohte.net/tasks/${reference.number}`}
      destination="in tq"
      describe={describeTask}
      placeholder={{ state: unknownTaskState, card: { icon: taskCardIcon } }}
    />
  ) : (
    <StoredItemLink
      {...props}
      store={items?.github}
      itemKey={reference.text}
      // GitHub moves an issue URL to the pull request if that is what it is.
      href={`https://github.com/${reference.text.replace('#', '/issues/')}`}
      destination="on GitHub"
      describe={describeGithubItem}
      placeholder={{
        state: unknownGithubState,
        card: { icon: pullRequestStates.open.icon },
      }}
    />
  )
}

function StoredItemLink<T>({
  reference,
  children,
  display,
  sheet,
  open,
  store,
  itemKey,
  href,
  destination,
  describe,
  placeholder,
}: ItemLinkProps & {
  store: ReferenceStore<T> | undefined
  itemKey: string
  href: string
  destination: 'in tq' | 'on GitHub'
  describe: (item: T) => ItemView
  // Shown while the item is being looked up, or when that has failed.
  placeholder: ItemView
}) {
  const lookup = useReference(store, itemKey)
  // An item without a record stays as written.
  if (
    store === undefined ||
    lookup === undefined ||
    lookup.status === 'missing'
  ) {
    return <>{children}</>
  }
  const view = lookup.status === 'found' ? describe(lookup.value) : placeholder

  return (
    <ReferenceLink
      href={href}
      newTab
      card={{
        ...view.card,
        reference: reference.text,
        status: lookup.status === 'found' ? undefined : lookup.status,
        state: lookup.status === 'found' ? view.state : undefined,
        hint: `Click to open ${destination} ↗`,
        actionLabel: `Open ${destination} ↗`,
      }}
      // Looks up again an item that has gone stale or has failed.
      onShowCard={() => {
        store.request([itemKey])
        store.retry(itemKey)
      }}
      sheet={sheet}
      open={open}
      {...(display === 'written'
        ? { children }
        : {
            state: view.state,
            identifier: reference.text,
            title: display === 'title' ? view.card.title : undefined,
          })}
    />
  )
}
