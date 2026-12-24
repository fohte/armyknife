import type { CardType } from '#card-references'
import type { ReferenceState } from '#components/reference-icon'
import type {
  ReferencedCard,
  ReferencedGithubItem,
  ReferencedTask,
} from '#referenced-items'

const box =
  'M5 3h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z'
const ring = 'M22 12a10 10 0 1 1-20 0 10 10 0 0 1 20 0z'
// The two commit dots that the pull request icons share.
const commits =
  'M9 6a3 3 0 1 1-6 0 3 3 0 0 1 6 0zM21 18a3 3 0 1 1-6 0 3 3 0 0 1 6 0z'
const check = 'M8 12l3 3 5-6'

const white = 'var(--aw-text-primary)'
const green = 'var(--aw-color-success)'
const gray = 'var(--aw-color-neutral)'
const violet = 'var(--aw-color-merged)'
const red = 'var(--aw-color-error)'

export const taskStates: Record<ReferencedTask['state'], ReferenceState> = {
  todo: { icon: box, color: white, label: 'To do' },
  completed: { icon: `${box}${check}`, color: green, label: 'Completed' },
  not_planned: {
    icon: `${box}M9 9l6 6M15 9l-6 6`,
    color: gray,
    label: 'Not planned',
  },
  duplicate: {
    icon: 'M20 8h-8a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2h8a2 2 0 0 0 2-2v-8a2 2 0 0 0-2-2zM4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2',
    color: gray,
    label: 'Duplicate',
  },
}

export const issueStates: Record<
  Extract<ReferencedGithubItem, { kind: 'issue' }>['state'],
  ReferenceState
> = {
  open: {
    icon: `${ring}M13 12a1 1 0 1 1-2 0 1 1 0 0 1 2 0z`,
    color: green,
    label: 'Open',
  },
  closed: { icon: `${ring}${check}`, color: violet, label: 'Closed' },
}

export const pullRequestStates: Record<
  Extract<ReferencedGithubItem, { kind: 'pull_request' }>['state'],
  ReferenceState
> = {
  open: {
    icon: `${commits}M13 6h3a2 2 0 0 1 2 2v7M6 9v12`,
    color: green,
    label: 'Open',
  },
  draft: {
    icon: `${commits}M6 9v12M18 5.5V6M18 10.5v1`,
    color: gray,
    label: 'Draft',
  },
  merged: {
    icon: `${commits}M6 21V9a9 9 0 0 0 9 9`,
    color: violet,
    label: 'Merged',
  },
  closed: {
    icon: `${commits}M6 9v12M21 3l-6 6M21 9l-6-6M18 12v3`,
    color: red,
    label: 'Closed',
  },
}

export function githubItemState(item: ReferencedGithubItem): ReferenceState {
  return item.kind === 'issue'
    ? issueStates[item.state]
    : pullRequestStates[item.state]
}

export const cardKinds: Record<CardType, { icon: string; label: string }> = {
  proposal: {
    icon: 'M6 3v12M21 6a3 3 0 1 1-6 0 3 3 0 0 1 6 0zM9 18a3 3 0 1 1-6 0 3 3 0 0 1 6 0zM18 9a9 9 0 0 1-9 9',
    label: 'Proposal',
  },
  todo: {
    icon: 'M3 17l2 2 4-4M3 7l2 2 4-4M13 6h8M13 12h8M13 18h8',
    label: 'To-do',
  },
}

export function cardState(
  type: CardType,
  state: ReferencedCard['state'],
): ReferenceState {
  switch (state) {
    case 'waiting':
      return {
        icon: cardKinds[type].icon,
        color: 'var(--aw-color-warning)',
        label: 'Waiting for you',
      }
    case 'answered':
      return { icon: `${ring}${check}`, color: white, label: 'Answered' }
    case 'done':
      return { icon: `${ring}${check}`, color: green, label: 'Done' }
    case 'withdrawn':
      return { icon: `${ring}M5 5l14 14`, color: gray, label: 'Withdrawn' }
  }
}

// For a card whose lookup is running or has failed.
export function unknownCardState(type: CardType): ReferenceState {
  return { ...cardKinds[type], color: gray }
}

// For an item whose lookup is running or has failed.
export const unknownTaskState: ReferenceState = {
  icon: box,
  color: gray,
  label: 'tq task',
}
export const unknownGithubState: ReferenceState = {
  icon: 'M4 9h16M4 15h16M10 3L8 21M16 3l-2 18',
  color: gray,
  label: 'GitHub',
}

export const taskCardIcon =
  'M21 10.5V19a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h12.5M9 11l3 3L22 4'
