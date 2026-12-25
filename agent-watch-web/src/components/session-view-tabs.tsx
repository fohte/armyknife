import '#components/session-view-tabs.css'

import { useEffect, useRef } from 'react'

export type SessionViewTab = {
  id: string
  label: string
  count?: number
}

export type SessionTabReference = {
  sessionId: string
  tabId: string
  // The draft to select in the `review-document` tab.
  documentId?: string
}

type SessionViewTabsProps = {
  tabs: readonly SessionViewTab[]
  activeTabId: string
  onSelect: (id: string) => void
}

export function SessionViewTabs({
  tabs,
  activeTabId,
  onSelect,
}: SessionViewTabsProps) {
  const tabListRef = useRef<HTMLDivElement>(null)
  const activeTabRef = useRef<HTMLButtonElement>(null)
  const tabOrderKey = tabs.map(({ id }) => id).join('\0')

  useEffect(() => {
    activeTabRef.current?.scrollIntoView({
      block: 'nearest',
      inline: 'nearest',
    })
  }, [activeTabId, tabOrderKey])

  return (
    <div
      className="session-view-tabs"
      ref={tabListRef}
      role="tablist"
      aria-label="Session views"
      onKeyDown={(event) => {
        if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return
        const currentIndex = tabs.findIndex((tab) => tab.id === activeTabId)
        if (currentIndex < 0 || tabs.length < 2) return
        event.preventDefault()
        const direction = event.key === 'ArrowRight' ? 1 : -1
        const nextIndex = (currentIndex + direction + tabs.length) % tabs.length
        const nextTab = tabs[nextIndex]
        if (nextTab === undefined) return
        onSelect(nextTab.id)
        const tabList = tabListRef.current
        if (tabList === null) return
        tabList
          .querySelectorAll<HTMLButtonElement>('[role="tab"]')
          .item(nextIndex)
          .focus()
      }}
    >
      {tabs.map((tab, index) => (
        <button
          key={tab.id}
          id={`session-view-tab-${tab.id}`}
          ref={tab.id === activeTabId ? activeTabRef : undefined}
          className="session-view-tab"
          type="button"
          role="tab"
          aria-selected={tab.id === activeTabId}
          aria-controls={`session-view-panel-${tab.id}`}
          title={`${tab.label} (⌥${String(index + 1)})`}
          onClick={() => {
            onSelect(tab.id)
          }}
        >
          <span className="session-view-tab-label">
            <span>{tab.label}</span>
            {tab.count === undefined ? null : (
              <span className="session-view-tab-count">{tab.count}</span>
            )}
          </span>
        </button>
      ))}
    </div>
  )
}
