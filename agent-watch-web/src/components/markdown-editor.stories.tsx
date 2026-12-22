import { languages } from '@codemirror/language-data'
import type { Meta, StoryObj } from '@storybook/react-vite'

import { MarkdownEditor } from '#components/markdown-editor'

const sqlLanguage = languages.find((language) => language.name === 'SQL')

const meta = {
  component: MarkdownEditor,
  args: {
    disabled: false,
    onChange: () => undefined,
  },
  decorators: [
    (Story) => (
      <div
        style={{
          width: '640px',
          height: '320px',
          padding: '24px',
          background: '#0a0a0a',
        }}
      >
        <Story />
      </div>
    ),
  ],
} satisfies Meta<typeof MarkdownEditor>

export default meta
type Story = StoryObj<typeof meta>

export const MarkdownUsesTheGithubDarkPalette: Story = {
  name: 'the editor colours headings, emphasis, links, list markers and inline code',
  args: {
    value: `# Retry policy

Use *retrying* with **strong validation** and the [request guide](https://example.com/guide).

- Retry transient failures
- Stop after \`MAX_ATTEMPTS\` tries`,
  },
}

export const SqlCodeUsesItsLanguagePalette: Story = {
  name: 'the editor colours a fenced sql block by language',
  loaders: [
    async () => {
      await sqlLanguage?.load()
      return {}
    },
  ],
  args: {
    value: `\`\`\`sql
SELECT id, name
FROM retry_jobs
WHERE attempt_count > 2;
\`\`\``,
  },
}
