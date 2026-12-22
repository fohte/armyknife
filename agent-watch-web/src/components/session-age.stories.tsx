import type { Meta, StoryObj } from '@storybook/react-vite'

import { SessionAge } from '#components/session-row'

const meta = {
  component: SessionAge,
  args: {
    elapsedSeconds: 1200,
  },
} satisfies Meta<typeof SessionAge>

export default meta
type Story = StoryObj<typeof meta>

export const TheAgeUsesACompactElapsedDuration: Story = {
  name: 'The session age uses a compact elapsed duration',
}
