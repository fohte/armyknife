import '#components/item-link.css'

import { type ReactNode, useContext } from 'react'

import { cardKey, cardMessageId, type CardType } from '#card-references'
import {
  cardKinds,
  cardState,
  issueStates,
  pullRequestStates,
  taskCardIcon,
  taskStates,
  unknownCardState,
  unknownGithubState,
  unknownTaskState,
} from '#components/item-reference-state'
import type { Reference } from '#components/markdown-references'
import { useMarkdownSessionLinks } from '#components/markdown-session-links'
import { formatMessageTime } from '#components/message-time'
import type { ReferenceCardContent } from '#components/reference-card'
import type { ReferenceState } from '#components/reference-icon'
import { ReferenceLink } from '#components/reference-link'
import { ReferenceTitle } from '#components/reference-title'
import { TaskSessions } from '#components/task-sessions'
import { type ReferenceStore, useReference } from '#reference-store'
import {
  type ReferencedCard,
  type ReferencedGithubItem,
  ReferencedItemsContext,
  type ReferencedTask,
} from '#referenced-items'

type ItemLinkProps = {
  reference: Exclude<Reference, { kind: 'session' }>
  children: ReactNode
  // 'written' keeps the characters, as in code. 'number' puts the state icon
  // before the reference, and 'title' also puts the title after it.
  display: 'written' | 'number' | 'title'
  sheet?: boolean | undefined
  open?: boolean | undefined
}

type ItemView = {
  state: ReferenceState
  card: Pick<
    ReferenceCardContent,
    'icon' | 'side' | 'title' | 'meta' | 'body'
  > &
    // What differs from the link's state, or from what its kind of link says.
    Partial<Pick<ReferenceCardContent, 'state' | 'hint' | 'actionLabel'>>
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
      body: (
        <>
          {task.labels.length === 0 ? null : <Labels labels={task.labels} />}
          <TaskSessions number={task.number} />
        </>
      ),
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

function CardOptions({ card }: { card: ReferencedCard }) {
  return card.options === undefined ? null : (
    <ul
      className="item-link-options"
      data-resolved={card.state === 'waiting' ? undefined : 'true'}
    >
      {card.options.map((option, index) => (
        <li
          key={String(index)}
          data-chosen={option.chosen ? 'true' : undefined}
        >
          <span aria-hidden="true">{option.chosen ? '✓' : '·'}</span>
          <span>
            {option.label}
            {option.chosen ? <span className="sr-only"> (chosen)</span> : null}
          </span>
        </li>
      ))}
    </ul>
  )
}

function describeCard(type: CardType, card: ReferencedCard): ItemView {
  const state = cardState(type, card.state)
  return {
    state,
    card: {
      icon: cardKinds[type].icon,
      side: cardKinds[type].label,
      title: <ReferenceTitle>{card.title}</ReferenceTitle>,
      // The card names an answer in the color of the text around it.
      state:
        card.state === 'answered'
          ? { ...state, color: 'var(--aw-text-body)' }
          : state,
      meta: formatMessageTime(card.resolvedAt) ?? undefined,
      body:
        type === 'proposal' ? (
          <CardOptions card={card} />
        ) : card.detail === undefined ? undefined : (
          <p className="item-link-detail">{card.detail}</p>
        ),
      ...(card.state === 'waiting'
        ? { hint: 'Click to answer', actionLabel: 'Answer' }
        : {}),
    },
  }
}

export function ItemLink(props: ItemLinkProps) {
  const items = useContext(ReferencedItemsContext)
  const { onSelectCard } = useMarkdownSessionLinks()
  const { reference } = props

  if (reference.kind === 'task') {
    return (
      <StoredItemLink
        {...props}
        store={items?.tasks}
        itemKey={reference.number}
        href={`https://tq.fohte.net/tasks/${reference.number}`}
        newTab
        hint="Click to open in tq ↗"
        actionLabel="Open in tq ↗"
        // Asked only for a shown card: the server runs tq once for each task.
        onShowCard={() => {
          items?.taskSessions.request([reference.number])
          items?.taskSessions.retry(reference.number)
        }}
        describe={describeTask}
        placeholder={{
          state: unknownTaskState,
          card: { icon: taskCardIcon },
        }}
      />
    )
  }

  if (reference.kind === 'card') {
    const { sessionId, type, seq } = reference
    const query = new URLSearchParams({
      session: sessionId,
      message: cardMessageId(type, seq),
    })
    return (
      <StoredItemLink
        {...props}
        store={items?.cards}
        itemKey={cardKey(sessionId, type, seq)}
        href={`?${query.toString()}`}
        onOpen={
          onSelectCard === undefined
            ? undefined
            : () => {
                onSelectCard(sessionId, type, seq)
              }
        }
        hint="Click to go to the card"
        actionLabel="Go to the card"
        describe={(card) => describeCard(type, card)}
        placeholder={{
          state: unknownCardState(type),
          card: {
            icon: cardKinds[type].icon,
            side: cardKinds[type].label,
          },
        }}
      />
    )
  }

  return (
    <StoredItemLink
      {...props}
      store={items?.github}
      itemKey={reference.text}
      // GitHub moves an issue URL to the pull request if that is what it is.
      href={`https://github.com/${reference.text.replace('#', '/issues/')}`}
      newTab
      hint="Click to open on GitHub ↗"
      actionLabel="Open on GitHub ↗"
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
  newTab,
  onOpen,
  hint,
  actionLabel,
  describe,
  placeholder,
  onShowCard,
}: ItemLinkProps & {
  store: ReferenceStore<T> | undefined
  itemKey: string
  href: string
  newTab?: boolean | undefined
  // Replaces navigation on a plain click.
  onOpen?: (() => void) | undefined
  hint: string
  actionLabel: string
  describe: (item: T) => ItemView
  // Shown while the item is being looked up, or when that has failed.
  placeholder: ItemView
  onShowCard?: (() => void) | undefined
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
      newTab={newTab}
      onOpen={onOpen}
      card={{
        hint,
        actionLabel,
        ...view.card,
        reference: reference.text,
        status: lookup.status === 'found' ? undefined : lookup.status,
        state:
          lookup.status === 'found'
            ? (view.card.state ?? view.state)
            : undefined,
      }}
      // Looks up again an item that has gone stale or has failed.
      onShowCard={() => {
        store.request([itemKey])
        store.retry(itemKey)
        onShowCard?.()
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
