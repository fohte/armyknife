import '#index.css'

import { act, type ComponentProps } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

import { PendingCards } from '#components/pending-cards'
import { sessionWaitingForCritReview } from '#components/pending-cards-fixtures.test'
import type { PendingCard, Session, SessionActions } from '#types'

const viewedFrom = vi.hoisted(() => ({ hostname: null as string | null }))

vi.mock('#components/web-ui-target-url', async (importOriginal) => {
  const original =
    await importOriginal<typeof import('#components/web-ui-target-url')>()
  const webUiTargetUrl: typeof original.webUiTargetUrl = (target, hostname) =>
    original.webUiTargetUrl(target, viewedFrom.hostname ?? hostname)
  return { ...original, webUiTargetUrl }
})

const session: Session = {
  id: 'sample-parent',
  category: 'needs_action',
  kind: null,
  isPaused: false,
  title: 'Review the sample flow',
  preview: null,
  elapsedSeconds: 0,
  unread: false,
  task: null,
  repo: 'example/sample',
  project: 'sample flow',
  parent: null,
  ancestorSessionIds: [],
  pullRequest: null,
}

const actions: SessionActions = {
  message: true,
  answerQuestion: true,
  interrupt: true,
  openInTerminal: true,
  rewind: false,
}

const proposal: PendingCard = {
  sessionId: session.id,
  sessionTitle: session.title,
  own: true,
  item: {
    type: 'proposal',
    seq: 1,
    title: 'Choose a sample option',
    summary: 'Select one sample option.',
    options: [
      {
        label: 'First option',
        description: 'The first sample choice.',
        pros: [],
        cons: [],
        recommended: true,
      },
      {
        label: 'Second option',
        description: 'The second sample choice.',
        pros: [],
        cons: [],
        recommended: false,
      },
    ],
    answer: null,
    resolved: false,
    resolution: null,
    createdAt: '2026-01-01T00:00:00Z',
    comment: null,
  },
}

const todo: PendingCard = {
  sessionId: session.id,
  sessionTitle: session.title,
  own: true,
  item: {
    type: 'todo',
    seq: 2,
    title: 'Check the sample result',
    detail: 'Open the sample result and review it.',
    folded: false,
    addedFolded: false,
    completed: false,
    resolution: null,
    createdAt: '2026-01-01T00:01:00Z',
    comment: null,
  },
}

const childReview = sessionWaitingForCritReview('sample-child', {
  ancestorSessionIds: [session.id],
  title: 'Review the sample output',
})

let container: HTMLDivElement
let root: Root | null = null

function props(
  overrides: Partial<ComponentProps<typeof PendingCards>> = {},
): ComponentProps<typeof PendingCards> {
  return {
    session,
    sessions: [],
    cards: [todo, proposal],
    isMobile: false,
    actions,
    actionsReady: true,
    onOpenChange: vi.fn(),
    onAction: vi.fn(() => Promise.resolve(true)),
    onSelectSession: vi.fn(),
    onCardEditingChange: vi.fn(),
    ...overrides,
  }
}

function render(componentProps: ComponentProps<typeof PendingCards>) {
  root ??= createRoot(container)
  act(() => {
    root?.render(<PendingCards {...componentProps} />)
  })
}

function requireElement<T extends Element>(element: T | null | undefined): T {
  if (element === null || element === undefined) {
    throw new Error('Expected element was not rendered')
  }
  return element
}

async function click(selector: string) {
  await act(async () => {
    await userEvent.click(requireElement(document.querySelector(selector)))
  })
}

beforeEach(() => {
  container = document.createElement('div')
  document.body.append(container)
})

afterEach(() => {
  act(() => {
    root?.unmount()
  })
  root = null
  container.remove()
  viewedFrom.hostname = null
})

it('counts mixed cards in one line and opens the oldest item first', async () => {
  render(props())

  const line = requireElement(document.querySelector('.pending-cards-line'))
  async function getRenderedPendingState() {
    const lineParts = Array.from(line.children, (part) => part.textContent)
    await click('.pending-cards-line')
    return {
      lineParts,
      expandedTitle: document.querySelector(
        '.pending-card-row[aria-expanded="true"] strong',
      )?.textContent,
    }
  }

  expect(await getRenderedPendingState()).toEqual({
    lineParts: ['', '2 waiting for you', '1 proposal · 1 to-do', ''],
    expandedTitle: 'Choose a sample option',
  })
})

it('routes number shortcuts to the proposal that is open in the list', async () => {
  render(props())
  await click('.pending-cards-line')
  await act(async () => {
    await userEvent.keyboard('2')
  })

  expect(
    Array.from(
      document.querySelectorAll<HTMLInputElement>(
        '.chat-proposal-option input',
      ),
      (input) => input.checked,
    ),
  ).toEqual([false, true])
})

it('removes an answered proposal and opens the next waiting card', async () => {
  const onAction = vi.fn<ComponentProps<typeof PendingCards>['onAction']>(() =>
    Promise.resolve(true),
  )
  render(props({ onAction }))
  await click('.pending-cards-line')
  await click('.chat-proposal-option input')
  await click('.chat-proposal-actions .aw-button--primary')

  function getRenderedPendingState() {
    return {
      proposal: document.querySelector('.chat-proposal-card') !== null,
      todo: document.querySelector('.chat-todo-card') !== null,
      openedTitle: document.querySelector(
        '.pending-card-row[aria-expanded="true"] strong',
      )?.textContent,
    }
  }

  expect(getRenderedPendingState()).toEqual({
    proposal: false,
    todo: true,
    openedTitle: 'Check the sample result',
  })
})

it('keeps proposal drafts when another row opens and the list closes', async () => {
  const draftProposal: PendingCard = {
    ...proposal,
    sessionId: 'draft-session',
    item: { ...proposal.item, seq: 41 },
  }
  const draftTodo: PendingCard = {
    ...todo,
    sessionId: 'draft-session',
    item: { ...todo.item, seq: 42, createdAt: '2026-01-01T00:02:00Z' },
  }
  render(props({ cards: [draftProposal, draftTodo] }))
  await click('.pending-cards-line')
  await act(async () => {
    const secondOption = document.querySelectorAll<HTMLInputElement>(
      '.chat-proposal-option input',
    )[1]
    await userEvent.click(requireElement(secondOption))
  })
  await act(async () => {
    await userEvent.type(
      requireElement(
        document.querySelector<HTMLTextAreaElement>('.chat-proposal-comment'),
      ),
      'Keep this note for later.',
    )
  })
  await act(async () => {
    const secondRow = document.querySelectorAll<HTMLButtonElement>(
      '.pending-card-row-trigger',
    )[1]
    await userEvent.click(requireElement(secondRow))
  })
  await click('.pending-card-row-trigger')

  function getProposalDraft() {
    return {
      selected: Array.from(
        document.querySelectorAll<HTMLInputElement>(
          '.chat-proposal-option input',
        ),
        (input) => input.checked,
      ),
      comment: document.querySelector<HTMLTextAreaElement>(
        '.chat-proposal-comment',
      )?.value,
    }
  }

  expect(getProposalDraft()).toEqual({
    selected: [false, true],
    comment: 'Keep this note for later.',
  })
  await click('.pending-cards-line')
  await click('.pending-cards-line')
  expect(getProposalDraft()).toEqual({
    selected: [false, true],
    comment: 'Keep this note for later.',
  })
})

it('closes the phone sheet after a failed answer and restores its draft', async () => {
  render(
    props({
      isMobile: true,
      onAction: () => Promise.resolve(false),
    }),
  )
  await click('.pending-cards-line')
  await click('.chat-proposal-option input')
  await act(async () => {
    await userEvent.type(
      requireElement(
        document.querySelector<HTMLTextAreaElement>('.chat-proposal-comment'),
      ),
      'Keep this answer until the request succeeds.',
    )
  })
  await click('.chat-proposal-actions .aw-button--primary')
  const sheetClosed = document.querySelector('.pending-cards-sheet') === null
  await click('.pending-cards-line')

  function getFailedAnswerState() {
    return {
      sheetClosed,
      proposalVisible: document.querySelector('.chat-proposal-card') !== null,
      comment: document.querySelector<HTMLTextAreaElement>(
        '.chat-proposal-comment',
      )?.value,
    }
  }

  expect(getFailedAnswerState()).toEqual({
    sheetClosed: true,
    proposalVisible: true,
    comment: 'Keep this answer until the request succeeds.',
  })
})

it('marks the line and a session-deferred to-do as later', () => {
  const laterTodo: PendingCard = {
    ...todo,
    item: { ...todo.item, folded: true, addedFolded: true },
  }
  render(props({ cards: [laterTodo], defaultOpen: true }))
  const line = requireElement(document.querySelector('.pending-cards-line'))

  function getRenderedPendingState() {
    return {
      laterOnly: line.parentElement?.getAttribute('data-later-only'),
      lineParts: Array.from(line.children, (part) => part.textContent),
      rowHeading: document.querySelector('.pending-card-row-heading')
        ?.textContent,
      foldedLabel: document.querySelector('.chat-todo-folded-label')
        ?.textContent,
    }
  }

  expect(getRenderedPendingState()).toEqual({
    laterOnly: 'true',
    lineParts: ['', 'To-do · later', 'Check the sample result', ''],
    rowHeading: 'Review the sample resultlater · set by the session',
    foldedLabel: 'To-do · later · set by the session',
  })
})

it('orders a pending review with cards by its waiting time', () => {
  const oldestTodo: PendingCard = {
    ...todo,
    item: { ...todo.item, createdAt: '2001-01-01T00:00:00Z' },
  }
  render(
    props({ sessions: [childReview], cards: [oldestTodo], defaultOpen: true }),
  )

  expect(
    Array.from(
      document.querySelectorAll('.pending-card-row-trigger strong'),
      (item) => item.textContent,
    ),
  ).toEqual(['Check the sample result', 'crit のレビュー'])
})

it('opens the child crit review from its pending row', async () => {
  render(props({ sessions: [childReview], cards: [], defaultOpen: true }))
  await click('.pending-card-review-open')

  expect(
    document
      .querySelector('.web-ui-pane.is-fullscreen iframe')
      ?.getAttribute('src'),
  ).toBe(`http://${location.hostname}:4100/${childReview.id}`)
})

it('keeps an opened crit pane mounted when its review leaves the list', async () => {
  render(props({ sessions: [childReview], cards: [], defaultOpen: true }))
  await click('.pending-card-review-open')
  render(props({ sessions: [], cards: [] }))

  expect(
    document
      .querySelector('.web-ui-pane.is-fullscreen iframe')
      ?.getAttribute('src'),
  ).toBe(`http://${location.hostname}:4100/${childReview.id}`)
})

it('opens the child conversation from the review From link', async () => {
  const onSelectSession = vi.fn()
  render(
    props({
      sessions: [childReview],
      cards: [],
      defaultOpen: true,
      onSelectSession,
    }),
  )
  await click('.pending-card-from')

  expect(onSelectSession.mock.calls).toEqual([[childReview.id]])
})

it('closes the desktop list with Escape and returns focus to the line', async () => {
  render(props({ defaultOpen: true }))
  await act(async () => {
    await userEvent.click(
      requireElement(document.querySelector('.chat-proposal-comment')),
    )
  })
  await act(async () => {
    await userEvent.keyboard('{Escape}')
  })

  function getEscapeState() {
    return {
      listOpen: document.querySelector('.pending-cards-list') !== null,
      lineExpanded: document
        .querySelector('.pending-cards-line')
        ?.getAttribute('aria-expanded'),
      focusReturned: document.activeElement?.matches('.pending-cards-line'),
    }
  }

  expect(getEscapeState()).toEqual({
    listOpen: false,
    lineExpanded: 'false',
    focusReturned: true,
  })
})

it.each([
  { name: 'an IME composition', isComposing: true, role: null },
  { name: 'a menu', isComposing: false, role: 'menu' },
])(
  'leaves the desktop list open while Escape belongs to $name',
  ({ isComposing, role }) => {
    render(props({ defaultOpen: true }))
    const boundary = document.createElement('div')
    if (role !== null) boundary.setAttribute('role', role)
    document.body.append(boundary)
    const event = new KeyboardEvent('keydown', {
      key: 'Escape',
      bubbles: true,
      isComposing,
    })
    act(() => {
      boundary.dispatchEvent(event)
    })

    expect(document.querySelector('.pending-cards-list') !== null).toBe(true)
    boundary.remove()
  },
)
