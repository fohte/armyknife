import '#components/session-view-panel-stack.css'

import type { ReactNode } from 'react'

import type { SessionViewTab } from '#components/session-view-tabs'
import { SessionViewTabs } from '#components/session-view-tabs'

type SessionViewPanelStackProps = {
  tabs: readonly SessionViewTab[]
  activeTabId: string
  visitedTabIds: ReadonlySet<string>
  panels: readonly { id: string; content: ReactNode }[]
  onSelect: (id: string) => void
  children: ReactNode
}

export function SessionViewPanelStack({
  tabs,
  activeTabId,
  visitedTabIds,
  panels,
  onSelect,
  children,
}: SessionViewPanelStackProps) {
  return (
    <div className="session-view-panel-stack">
      {tabs.length < 2 ? null : (
        <SessionViewTabs
          tabs={tabs}
          activeTabId={activeTabId}
          onSelect={onSelect}
        />
      )}
      <div
        id="session-view-panel-conversation"
        className="conversation-pane-body"
        role={tabs.length < 2 ? undefined : 'tabpanel'}
        aria-labelledby={
          tabs.length < 2 ? undefined : 'session-view-tab-conversation'
        }
        hidden={activeTabId !== 'conversation'}
      >
        {children}
      </div>
      {panels.map(({ id, content }) => {
        const visited = visitedTabIds.has(id)
        return (
          <div
            key={id}
            id={`session-view-panel-${id}`}
            className="session-view-panel-content"
            role="tabpanel"
            aria-labelledby={`session-view-tab-${id}`}
            hidden={!visited || activeTabId !== id}
          >
            {visited ? content : null}
          </div>
        )
      })}
    </div>
  )
}
