import type { Meta, StoryObj } from '@storybook/react-vite'

import { WebUiPane } from '#components/web-ui-pane'

const meta = {
  component: WebUiPane,
  args: {
    name: 'Preview',
    url: 'http://127.0.0.1:4100/review/sample',
    onToggleFullScreen: () => undefined,
  },
  decorators: [
    (Story) => (
      <div style={{ width: '760px', height: '680px', display: 'flex' }}>
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof WebUiPane>

export default meta
type Story = StoryObj<typeof meta>

export const WebUiShowsItsUrl: Story = {
  name: 'the web UI shows its URL and preview',
  args: { previewMessage: 'The embedded page is shown here.' },
}

export const PhoneWebUiShowsItsUrl: Story = {
  name: 'the phone web UI shows its URL and preview',
  args: {
    url: 'https://preview.example.test/review/sample',
    targetUrlOverride: 'https://preview.example.test/review/sample',
    size: 'phone',
    previewMessage: 'The embedded page is shown here.',
  },
  decorators: [
    (Story) => (
      <div style={{ width: '390px', height: '844px', display: 'flex' }}>
        <Story />
      </div>
    ),
  ],
}

export const FullScreenWebUiOffersToExit: Story = {
  name: 'the full screen web UI shows a button to exit full screen',
  args: {
    isFullScreen: true,
    previewMessage: 'The embedded page is shown here.',
  },
}

export const PhoneFullScreenWebUiOffersToExit: Story = {
  ...PhoneWebUiShowsItsUrl,
  name: 'the phone full screen web UI shows a button to exit full screen',
  args: { ...PhoneWebUiShowsItsUrl.args, isFullScreen: true },
}

export const RemoteWebUiShowsItsLocalAddress: Story = {
  name: 'the web UI shows its local address when it is unavailable remotely',
  args: {
    url: 'http://127.0.0.1:4100/review/sample',
    hostname: 'watch.example.test',
  },
}
