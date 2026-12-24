import { expect, it } from 'vitest'

import type { SessionHistoryState } from '#session-history'
import { createSessionNavigationActions } from '#session-navigation-actions'
import type { Session } from '#types'

function session(id: string, category: Session['category']): Session {
  return {
    id,
    category,
    isPaused: false,
    kind: 'Question',
    title: 'Review a request',
    preview: 'Please choose a retry policy.',
    elapsedSeconds: 10,
    unread: true,
    task: null,
    repo: 'example/service',
    project: 'sample project',
    ancestorSessionIds: [],
    parent: null,
    pullRequest: null,
  }
}

it('requests composer focus through shared session-opening actions', () => {
  const focusRequests: string[] = []
  const navigations: Array<{
    state: SessionHistoryState
    mode: 'push' | 'replace' | undefined
  }> = []
  const expandedStates: boolean[] = []
  const initialState: SessionHistoryState = {
    selectedId: null,
    messageId: null,
    view: 'inbox',
    conversationOpen: false,
    newSessionMode: null,
    itemOpen: false,
  }
  const { selectSession, openConversation, openSessionInInbox } =
    createSessionNavigationActions({
      sessions: [session('sample-later-session', 'later')],
      requestComposerFocus: (sessionId) => focusRequests.push(sessionId),
      navigate: (update, mode) => {
        navigations.push({ state: update(initialState), mode })
      },
      navigateToMessage: () => undefined,
      setLaterExpanded: (expanded) => expandedStates.push(expanded),
      toggleToday: () => undefined,
    })

  openConversation('sample-conversation-session')
  selectSession('sample-linked-session')
  openSessionInInbox('sample-inbox-session', 'replace')
  openSessionInInbox('sample-later-session')

  const snapshot = () => ({ focusRequests, navigations, expandedStates })
  expect(snapshot()).toEqual({
    focusRequests: [
      'sample-conversation-session',
      'sample-linked-session',
      'sample-inbox-session',
      'sample-later-session',
    ],
    navigations: [
      {
        state: {
          selectedId: 'sample-conversation-session',
          messageId: null,
          view: 'inbox',
          conversationOpen: true,
          newSessionMode: null,
          itemOpen: false,
        },
        mode: undefined,
      },
      {
        state: {
          selectedId: 'sample-linked-session',
          messageId: null,
          view: 'inbox',
          conversationOpen: false,
          newSessionMode: null,
          itemOpen: false,
        },
        mode: undefined,
      },
      {
        state: {
          selectedId: 'sample-inbox-session',
          messageId: null,
          view: 'inbox',
          conversationOpen: true,
          newSessionMode: null,
          itemOpen: false,
        },
        mode: 'replace',
      },
      {
        state: {
          selectedId: 'sample-later-session',
          messageId: null,
          view: 'inbox',
          conversationOpen: true,
          newSessionMode: null,
          itemOpen: false,
        },
        mode: 'push',
      },
    ],
    expandedStates: [true],
  })
})

it('opens a linked message in its session and focuses the composer', () => {
  const focusRequests: string[] = []
  const messageNavigations: Array<[string, string]> = []
  const expandedStates: boolean[] = []
  const actions = createSessionNavigationActions({
    sessions: [session('later-session', 'later')],
    requestComposerFocus: (sessionId) => focusRequests.push(sessionId),
    navigate: () => undefined,
    navigateToMessage: (sessionId, messageId) => {
      messageNavigations.push([sessionId, messageId])
    },
    setLaterExpanded: (expanded) => expandedStates.push(expanded),
    toggleToday: () => undefined,
  })

  actions.openMessageInInbox('later-session', 'message-fixture')

  const snapshot = () => ({ focusRequests, messageNavigations, expandedStates })
  expect(snapshot()).toEqual({
    focusRequests: ['later-session'],
    messageNavigations: [['later-session', 'message-fixture']],
    expandedStates: [true],
  })
})
