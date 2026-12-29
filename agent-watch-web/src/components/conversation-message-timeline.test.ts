import { expect, it } from 'vitest'

import { getVisibleConversationMessageEntries } from '#components/conversation-message-timeline'
import type { ChatItem } from '#types'

const running: ChatItem = { type: 'tool_in_progress', tool: 'exec' }
const resting: ChatItem = {
  type: 'tool_in_progress',
  tool: 'sleep',
  rest: {
    since: '2030-05-02T14:02:00+00:00',
    until: '2030-05-02T14:32:00+00:00',
  },
}

it.each([
  { category: 'in_progress' as const, visible: [] },
  { category: 'needs_action' as const, visible: [running] },
])(
  'leaves a rest to the tool summary in a $category session',
  ({ category, visible }) => {
    expect(
      getVisibleConversationMessageEntries(
        [running, resting],
        category,
        undefined,
      ).map(({ message }) => message),
    ).toEqual(visible)
  },
)

it('hides an active tool while a stopped session is compacting', () => {
  expect(
    getVisibleConversationMessageEntries(
      [running, resting],
      'needs_action',
      '2030-05-02T14:13:00.000Z',
    ).map(({ message }) => message),
  ).toEqual([])
})
