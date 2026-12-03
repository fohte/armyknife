import type { Meta, StoryObj } from '@storybook/react-vite'

import { WebUiPane } from '#components/web-ui-pane'

const meta = {
  component: WebUiPane,
  args: {
    name: 'crit',
    url: 'http://127.0.0.1:5000/review/sample',
    onClose: () => undefined,
  },
  decorators: [
    (Story) => (
      <div style={{ width: '420px', height: '700px', display: 'flex' }}>
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof WebUiPane>

export default meta
type Story = StoryObj<typeof meta>

export const TheCritReviewPaneIsOpen: Story = {
  name: 'The crit review pane shows a preview',
  args: {
    previewMessage: 'The review content is shown here.',
  },
}

export const CritReviewFillsTheScreen: Story = {
  name: 'A fullscreen crit pane shows a preview',
  args: {
    defaultFullscreen: true,
    previewMessage: 'The review content is shown here.',
  },
}

export const CanvasPageFillsTheScreen: Story = {
  name: 'A fullscreen canvas pane shows a preview and deep link',
  args: {
    name: 'Canvas editor',
    url: 'http://localhost:43123/studio/pages/sample#page-fakehash',
    targetUrlOverride:
      'http://localhost:43123/studio/pages/sample#page-fakehash',
    defaultFullscreen: true,
    previewMessage: 'The canvas page is shown here.',
  },
}

export const PhoneCanvasPageHasCloseButton: Story = {
  name: 'A phone canvas preview shows its URL and close button',
  args: {
    name: 'Canvas editor',
    url: 'http://localhost:43123/studio/pages/sample#page-fakehash',
    targetUrlOverride:
      'http://localhost:43123/studio/pages/sample#page-fakehash',
    defaultFullscreen: true,
    size: 'phone',
    previewMessage: 'The canvas page is shown here.',
  },
}

export const PhoneWebUiTabShowsItsUrlAndControls: Story = {
  name: 'The phone status web UI tab shows its URL and controls',
  args: {
    name: 'Preview',
    url: 'https://example.test/dashboard',
    targetUrlOverride: 'https://example.test/dashboard',
    size: 'phone',
    previewMessage: 'The web interface is shown here.',
  },
  decorators: [
    (Story) => (
      <div style={{ width: '390px', height: '844px', display: 'flex' }}>
        <Story />
      </div>
    ),
  ],
}

export const PhoneWebUiPageFillsTheScreen: Story = {
  name: 'The phone status web UI page fills the screen',
  args: {
    name: 'Preview',
    url: 'https://example.test/dashboard',
    targetUrlOverride: 'https://example.test/dashboard',
    size: 'phone',
    defaultFullscreen: true,
    previewMessage: 'The web interface fills the screen.',
  },
  decorators: [
    (Story) => (
      <div style={{ width: '390px', height: '844px', display: 'flex' }}>
        <Story />
      </div>
    ),
  ],
}

export const RemotePaneOpensTheExposedUrl: Story = {
  name: 'A remote pane shows the exposed URL and a preview',
  args: {
    exposedUrl: 'https://review.example.invalid/review/sample',
    hostname: 'watch.example.invalid',
    previewMessage: 'The review content is shown here.',
  },
}

export const RemotePaneShowsTheLocalUrlWithoutExposure: Story = {
  name: 'A remote pane shows the local URL when exposure is unavailable',
  args: {
    hostname: 'watch.example.invalid',
  },
}
