import '#components/conversation-pane.css'

import type { Meta, StoryObj } from '@storybook/react-vite'
import type { ComponentProps, ComponentType } from 'react'

import { ReviewDocumentPanel } from '#components/review-document-panel'
import type { ReviewDocumentSummary } from '#components/review-document-summary'
import { SessionViewPanelStack } from '#components/session-view-panel-stack'
import { WebUiPane } from '#components/web-ui-pane'

const draftSummary: ReviewDocumentSummary = {
  id: 'fixture-pr-draft',
  kind: 'pr_draft',
  target: { repository: 'example/service', branch: 'feature/retry-policy' },
  canSave: true,
  canFinish: true,
}

const tabs = [
  { id: 'conversation', label: 'Conversation' },
  { id: 'crit', label: 'crit' },
  { id: 'review-document', label: 'PR draft' },
]

const conversation = (
  <div className="conversation-timeline-area">
    <div className="conversation-scroll">
      <p>The retry policy now works with slow destinations.</p>
    </div>
  </div>
)

function sessionPanels(size: 'desktop' | 'phone') {
  return [
    {
      id: 'review-document',
      content: (
        <div className="session-review-panel" data-size={size}>
          <ReviewDocumentPanel
            summary={draftSummary}
            isMobile={size === 'phone'}
            frontmatter={{
              title: 'Keep retries available for slow destinations',
              steps: { 'ready-for-translation': false, submit: false },
            }}
            body={
              '## Purpose\n\nKeep the retry policy useful when a destination takes longer to respond.'
            }
          />
        </div>
      ),
    },
    {
      id: 'crit',
      content: (
        <WebUiPane
          name="crit"
          url="http://127.0.0.1:43123/review/sample"
          previewMessage="Preview content for the sample web UI."
          size={size}
          onToggleFullScreen={() => undefined}
        />
      ),
    },
  ]
}

const desktopViewport = (Story: ComponentType) => (
  <div
    className="conversation-pane"
    data-mobile="false"
    style={{ width: '900px', height: '720px' }}
  >
    <Story />
  </div>
)

const phoneViewport = (Story: ComponentType) => (
  <div
    className="conversation-pane"
    data-mobile="true"
    style={{ width: '390px', height: '844px' }}
  >
    <Story />
  </div>
)

const stackArgs = (
  activeTabId: string,
  size: 'desktop' | 'phone',
): ComponentProps<typeof SessionViewPanelStack> => ({
  tabs,
  activeTabId,
  visitedTabIds: new Set(['conversation', 'crit', 'review-document']),
  panels: sessionPanels(size),
  onSelect: () => undefined,
  children: conversation,
})

const meta = {
  title: 'Session/SessionViewPanelStack',
  component: SessionViewPanelStack,
  args: stackArgs('conversation', 'desktop'),
} satisfies Meta<typeof SessionViewPanelStack>

export default meta
type Story = StoryObj<typeof meta>

export const DesktopConversationIsSelected: Story = {
  name: 'the desktop shows the conversation tab by default',
  args: stackArgs('conversation', 'desktop'),
  decorators: [desktopViewport],
}

export const DesktopWebUiIsSelected: Story = {
  name: 'the desktop shows a web UI tab and its preview',
  args: stackArgs('crit', 'desktop'),
  decorators: [desktopViewport],
}

export const DesktopDraftIsSelected: Story = {
  name: 'the desktop shows the draft tab with its review panel',
  args: stackArgs('review-document', 'desktop'),
  decorators: [desktopViewport],
}

export const PhoneConversationIsSelected: Story = {
  name: 'the phone shows the conversation tab by default',
  args: stackArgs('conversation', 'phone'),
  decorators: [phoneViewport],
}

export const PhoneWebUiIsSelected: Story = {
  name: 'the phone shows a web UI tab and its preview',
  args: stackArgs('crit', 'phone'),
  decorators: [phoneViewport],
}

export const PhoneDraftIsSelected: Story = {
  name: 'the phone shows the draft tab with its review panel',
  args: stackArgs('review-document', 'phone'),
  decorators: [phoneViewport],
}
