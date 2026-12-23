import { act, type ReactNode, useState } from 'react'
import { userEvent } from 'vitest/browser'

import { SessionViewPanelStack } from '#components/session-view-panel-stack'

export function SessionTabHarness({ children }: { children: ReactNode }) {
  const [activeTabId, setActiveTabId] = useState('conversation')
  return (
    <SessionViewPanelStack
      tabs={[
        { id: 'conversation', label: 'Conversation' },
        { id: 'web-ui-1', label: 'web UI' },
      ]}
      activeTabId={activeTabId}
      visitedTabIds={new Set(['conversation', 'web-ui-1'])}
      panels={[{ id: 'web-ui-1', content: <div>Web UI</div> }]}
      onSelect={setActiveTabId}
    >
      {children}
    </SessionViewPanelStack>
  )
}

export async function selectWebUiTab(container: ParentNode) {
  const tab = container.querySelector<HTMLButtonElement>(
    '#session-view-tab-web-ui-1',
  )
  if (tab === null) throw new Error('Expected the web UI session tab')
  await act(async () => {
    await userEvent.click(tab)
  })
}
