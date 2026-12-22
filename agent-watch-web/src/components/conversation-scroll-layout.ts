export type ConversationChildLayout = {
  element: HTMLElement
  cardId: string | null
  top: number
  height: number
  cardResolution: 'pending' | 'resolved' | null
}

export function readConversationChildLayout(
  scrollContainer: HTMLDivElement,
): ConversationChildLayout[] {
  return Array.from(scrollContainer.children).flatMap((child) =>
    child instanceof HTMLElement &&
    !child.classList.contains('conversation-load-older')
      ? [
          {
            element: child,
            cardId: child.dataset['conversationCardId'] ?? null,
            top: child.getBoundingClientRect().top,
            height: child.getBoundingClientRect().height,
            cardResolution: conversationCardResolution(child),
          },
        ]
      : [],
  )
}

export function movedConversationChildren(
  previous: readonly ConversationChildLayout[],
  current: readonly ConversationChildLayout[],
): Set<HTMLElement> {
  const currentElements = new Set(current.map(({ element }) => element))
  const previousShared = previous.filter(({ element }) =>
    currentElements.has(element),
  )
  const previousElements = new Set(previousShared.map(({ element }) => element))
  const currentShared = current.filter(({ element }) =>
    previousElements.has(element),
  )
  const currentPositions = new Map(
    currentShared.map(({ element }, index) => [element, index]),
  )
  return new Set(
    previousShared.flatMap(({ element }, index) => {
      const currentIndex = currentPositions.get(element)
      return currentIndex !== undefined && currentIndex !== index
        ? [element]
        : []
    }),
  )
}

export function hasConversationChildrenInsertedBeforePendingCards(
  previous: readonly ConversationChildLayout[],
  current: readonly ConversationChildLayout[],
): boolean {
  if (!previous.some(({ element }) => isPendingConversationCard(element))) {
    return false
  }
  const previousElements = new Set(previous.map(({ element }) => element))
  let pendingCardFollows = false
  for (const { element } of current.toReversed()) {
    if (!previousElements.has(element) && pendingCardFollows) return true
    if (isPendingConversationCard(element)) {
      pendingCardFollows = true
    }
  }
  return false
}

export function hasConversationChildrenInsertedBeforeVisibleChild(
  previous: readonly ConversationChildLayout[],
  current: readonly ConversationChildLayout[],
  viewport: Pick<DOMRect, 'top' | 'bottom'>,
): boolean {
  const previousElements = new Set(previous.map(({ element }) => element))
  const currentIndices = new Map(
    current.map(({ element }, index) => [element, index]),
  )
  const firstVisibleChild = previous.find(
    (child) =>
      child.top < viewport.bottom &&
      child.top + child.height > viewport.top &&
      currentIndices.has(child.element),
  )
  if (firstVisibleChild === undefined) return false
  const firstVisibleIndex = currentIndices.get(firstVisibleChild.element)
  return (
    firstVisibleIndex !== undefined &&
    current
      .slice(0, firstVisibleIndex)
      .some(({ element }) => !previousElements.has(element))
  )
}

export function hasConversationResolutionChanged(
  previous: readonly ConversationChildLayout[],
  current: readonly ConversationChildLayout[],
): boolean {
  const currentByElement = new Map(
    current.map((child) => [child.element, child]),
  )
  const currentByCardId = indexConversationChildrenByCardId(current)
  return previous.some((previousChild) => {
    const currentChild = findConversationChild(
      previousChild,
      currentByElement,
      currentByCardId,
    )
    return (
      currentChild !== undefined &&
      previousChild.cardResolution !== null &&
      currentChild.cardResolution !== previousChild.cardResolution
    )
  })
}

export function newlyResolvedConversationCards(
  previous: readonly ConversationChildLayout[],
  current: readonly ConversationChildLayout[],
): Set<HTMLElement> {
  const currentByElement = new Map(
    current.map((child) => [child.element, child]),
  )
  const currentByCardId = indexConversationChildrenByCardId(current)
  return new Set(
    previous.flatMap((previousChild) => {
      const currentChild = findConversationChild(
        previousChild,
        currentByElement,
        currentByCardId,
      )
      return previousChild.cardResolution === 'pending' &&
        currentChild?.cardResolution === 'resolved'
        ? [previousChild.element]
        : []
    }),
  )
}

export function indexConversationChildrenByCardId(
  children: readonly ConversationChildLayout[],
) {
  return new Map(
    children.flatMap((child) =>
      child.cardId === null ? [] : [[child.cardId, child] as const],
    ),
  )
}

export function findConversationChild(
  previous: ConversationChildLayout,
  currentByElement: ReadonlyMap<HTMLElement, ConversationChildLayout>,
  currentByCardId: ReadonlyMap<string, ConversationChildLayout>,
): ConversationChildLayout | undefined {
  return (
    currentByElement.get(previous.element) ??
    (previous.cardId === null
      ? undefined
      : currentByCardId.get(previous.cardId))
  )
}

export function isPendingConversationCard(element: HTMLElement): boolean {
  return (
    element.matches('.chat-proposal-card[data-answerable="true"]') ||
    element.matches('.chat-todo-card[data-resolution="pending"]')
  )
}

function conversationCardResolution(
  element: HTMLElement,
): ConversationChildLayout['cardResolution'] {
  if (element.classList.contains('chat-withdrawn-card')) return 'resolved'
  if (element.classList.contains('chat-proposal-card')) {
    return element.dataset['answerable'] === 'true' ? 'pending' : 'resolved'
  }
  if (element.classList.contains('chat-todo-card')) {
    return element.dataset['resolution'] === 'pending' ? 'pending' : 'resolved'
  }
  return null
}
