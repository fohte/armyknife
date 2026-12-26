import type { Meta, StoryObj } from '@storybook/react-vite'

import { WaitPaletteHeader } from '#components/wait-palette-header'

const noop = () => undefined

const meta = {
  component: WaitPaletteHeader,
  args: {
    isMobile: false,
    isSubmitting: false,
    sessionTitle: 'Prepare an imaginary announcement',
    sessionCategory: 'needs_action',
    query: '',
    searchRef: { current: null },
    activeDescendantId: undefined,
    controlledListIds: '',
    onQueryChange: noop,
    onBack: noop,
    onCancel: noop,
  },
} satisfies Meta<typeof WaitPaletteHeader>

export default meta

type Story = StoryObj<typeof meta>

export const Choose: Story = {
  name: 'the candidate search follows the session chip',
  args: { view: 'choose' },
}

export const NoTask: Story = {
  name: 'a session without a tq task has no search field',
  args: { view: 'noTask' },
}

export const LinkTask: Story = {
  name: 'the header searches the tq tasks to link',
  args: { view: 'linkTask' },
}
