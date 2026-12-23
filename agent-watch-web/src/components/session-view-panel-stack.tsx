import '#components/session-view-panel-stack.css'

import type { ReactNode } from 'react'

import { SessionConversationKeyboardActiveProvider } from '#components/session-conversation-keyboard-context'
import type { SessionViewTab } from '#components/session-view-tabs'
import { SessionViewTabs } from '#components/session-view-tabs'

type SessionViewPanelStackProps = {
  tabs: readonly SessionViewTab[]
  activeTabId: string
  visitedTabIds: ReadonlySet<string>
  panels: readonly { id: string; content: ReactNode }[]
  onSelect: (id: string) => void
  aside?: ReactNode
  children: ReactNode
}

export function SessionViewPanelStack({
  tabs,
  activeTabId,
  visitedTabIds,
  panels,
  onSelect,
  aside = null,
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
      <div className="session-view-panel-stack-row">
        <div className="session-view-panel-stack-body">
          <SessionConversationKeyboardActiveProvider
            value={activeTabId === 'conversation'}
          >
            <div
              id="session-view-panel-conversation"
              className="conversation-pane-body"
              data-active={activeTabId === 'conversation'}
              role={tabs.length < 2 ? undefined : 'tabpanel'}
              aria-labelledby={
                tabs.length < 2 ? undefined : 'session-view-tab-conversation'
              }
              aria-hidden={activeTabId !== 'conversation'}
              inert={activeTabId !== 'conversation'}
            >
              {children}
            </div>
          </SessionConversationKeyboardActiveProvider>
          {panels.map(({ id, content }) => {
            const visited = visitedTabIds.has(id)
            const active = visited && activeTabId === id
            return (
              <div
                key={id}
                id={`session-view-panel-${id}`}
                className="session-view-panel-content"
                data-active={active}
                role="tabpanel"
                aria-labelledby={`session-view-tab-${id}`}
                aria-hidden={!active}
                inert={!active}
              >
                {visited ? content : null}
              </div>
            )
          })}
        </div>
        {aside === null ? null : (
          <div className="session-view-panel-stack-aside">{aside}</div>
        )}
      </div>
    </div>
  )
}
