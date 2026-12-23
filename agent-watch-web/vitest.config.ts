import path from 'node:path'
import { fileURLToPath } from 'node:url'

import { storybookTest } from '@storybook/addon-vitest/vitest-plugin'
import { playwright } from '@vitest/browser-playwright'
import { configDefaults, defineConfig, mergeConfig } from 'vitest/config'

import viteConfig from './vite.config'

const dirname = path.dirname(fileURLToPath(import.meta.url))
const blockExternalRequestsArgs = [
  '--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE localhost',
]

function chromiumBrowser() {
  return {
    enabled: true,
    provider: playwright({
      launchOptions: { args: blockExternalRequestsArgs },
    }),
    headless: true,
    instances: [{ browser: 'chromium' as const }],
  }
}

const appTestFiles = [
  'src/components/async-action-feedback-host.browser.test.tsx',
  'src/async-action-feedback.browser.test.tsx',
  'src/use-until-done-feedback.browser.test.tsx',
  'src/use-pending-merge-retry-navigation.browser.test.tsx',
  'src/use-app-session-close.browser.test.tsx',
  'src/use-session-refresh-revisions.browser.test.tsx',
  'src/app-workspace.browser.test.tsx',
  'src/use-app-session-projection.browser.test.tsx',
  'src/components/session-elapsed-context.browser.test.tsx',
  'src/components/collapsible-text.test.tsx',
  'src/App.test.tsx',
  'src/components/update-notice.test.tsx',
  'src/components/mobile-nav-drawer.test.tsx',
  'src/components/new-session-form.browser.test.tsx',
  'src/use-new-session.browser.test.tsx',
  'src/components/new-session-panel.browser.test.tsx',
  'src/components/mobile-navigation-actions.browser.test.tsx',
  'src/components/inbox-session-list-item.browser.test.tsx',
  'src/components/mobile-sheet.browser.test.tsx',
  'src/components/pending-cards.browser.test.tsx',
  'src/components/pending-card-groups.browser.test.tsx',
  'src/components/pending-cards-inline.browser.test.tsx',
  'src/components/conversation-pane-view.browser.test.tsx',
  'src/components/inbox-filter-dialog.browser.test.tsx',
  'src/components/inbox-filter-saved-views.test.tsx',
  'src/components/file-overlay.browser.test.tsx',
  'src/components/file-reference-scope.browser.test.tsx',
  'src/components/activity-button.browser.test.tsx',
  'src/components/async-action-item.browser.test.tsx',
  'src/components/agent-watch-nav.test.tsx',
  'src/components/command-palette.test.tsx',
  'src/components/wait-palette.test.tsx',
  'src/command-palette-controller.browser.test.tsx',
  'src/session-history.browser.test.tsx',
  'src/components/confirm-dialog.browser.test.tsx',
  'src/components/restart-all-dialog.test.tsx',
  'src/components/session-discard-confirmation.browser.test.tsx',
  'src/components/conversation-message-row.browser.test.tsx',
  'src/components/message-actions.browser.test.tsx',
  'src/components/board-view.test.tsx',
  'src/components/conversation-pane.test.tsx',
  'src/components/conversation-timeline.test.tsx',
  'src/components/conversation-action-timeline.browser.test.tsx',
  'src/components/conversation-status-band.browser.test.tsx',
  'src/components/stuck-session-band.browser.test.tsx',
  'src/components/use-conversation-lifecycle-band.browser.test.tsx',
  'src/components/use-undelivered-prompt-actions.browser.test.tsx',
  'src/components/use-pane-snapshot.browser.test.tsx',
  'src/components/use-startup-deadline-refresh.browser.test.tsx',
  'src/components/use-review-document-summaries.browser.test.tsx',
  'src/components/conversation-pane-header.test.tsx',
  'src/components/merge-band.browser.test.tsx',
  'src/components/vibe-mode-control.browser.test.tsx',
  'src/components/session-pull-requests.test.tsx',
  'src/components/conversation-selection-reply.test.tsx',
  'src/components/user-with-content.browser.test.tsx',
  'src/components/image-lightbox.browser.test.tsx',
  'src/components/attachment-preview-list.browser.test.tsx',
  'src/components/question-card.test.tsx',
  'src/components/ended-question-card.test.tsx',
  'src/components/proposal-card.test.tsx',
  'src/components/todo-card.test.tsx',
  'src/components/file-attachment-card.test.tsx',
  'src/components/permission-denied-card.test.tsx',
  'src/components/permission-card.test.tsx',
  'src/components/message-composer.test.tsx',
  'src/components/use-composer-message.test.tsx',
  'src/components/web-ui-pane.test.tsx',
  'src/components/resizable-columns.test.tsx',
  'src/components/markdown-message.browser.test.tsx',
  'src/components/syntax-code-block.browser.test.tsx',
  'src/components/markdown-message-remount.browser.test.tsx',
  'src/components/later-group.browser.test.tsx',
  'src/components/session-link.browser.test.tsx',
  'src/components/item-link.browser.test.tsx',
  'src/components/tool-summary.browser.test.tsx',
  'src/components/peer-message.browser.test.tsx',
  'src/components/mobile-input-zoom.browser.test.tsx',
  'src/design-tokens.browser.test.tsx',
  'src/components/session-row.test.tsx',
  'src/components/session-row.browser.test.tsx',
  'src/components/repository-label.browser.test.tsx',
  'src/session-operation-context.browser.test.tsx',
  'src/components/session-task-links.test.tsx',
  'src/components/pull-request-list-panel.test.tsx',
  'src/components/inbox-view.test.tsx',
  'src/components/inbox-view.browser.test.tsx',
  'src/components/inbox-sort-control.browser.test.tsx',
  'src/components/session-status-panel.test.tsx',
  'src/components/session-view-panel-stack.test.tsx',
  'src/components/session-view-tabs.test.tsx',
  'src/components/use-conversation-session-tabs.test.tsx',
  'src/use-session-view-layout.test.tsx',
  'src/components/use-focus-trap.browser.test.tsx',
  'src/components/review-document-labels.test.tsx',
  'src/components/use-review-document-labels.test.tsx',
  'src/components/review-document-panel.test.tsx',
  'src/components/review-document-title-field.test.tsx',
  'src/components/review-draft-switcher.browser.test.tsx',
  'src/components/review-document-conflict.browser.test.tsx',
  'src/components/use-conversation-status-panel.test.tsx',
  'src/components/pull-request-list-panel.browser.test.tsx',
  'src/components/session-tree-panel.test.tsx',
  'src/components/inbox-conversation-panes.test.tsx',
  'src/components/running-tasks-panel.test.tsx',
  'src/components/session-tasks-panel.test.tsx',
  'src/components/agent-usage-context.browser.test.tsx',
  'src/components/persistent-work-type-actions.browser.test.tsx',
  'src/components/persistent-work-type-status.browser.test.tsx',
  'src/components/session-usage-row.browser.test.tsx',
  'src/components/use-session-work-type.browser.test.tsx',
  'src/components/quota-panel.browser.test.tsx',
]
const unitTestExcludedFiles = [
  ...configDefaults.exclude,
  ...appTestFiles,
  // These shared fixtures and helpers match Vitest's test-file pattern but have no test suites.
  'src/new-session-story-fixtures.test.ts',
  'src/components/pending-cards-fixtures.test.ts',
  'src/components/file-story-fixtures.test.ts',
  'src/components/peer-message-fixtures.test.ts',
  'src/components/use-session-work-type-fixtures.test.ts',
  'src/components/session-view-tab-fixtures.test.tsx',
  'src/components/task-sessions-fixtures.test.ts',
  'src/image-lightbox-state.test.ts',
  'src/components/permission-command-helpers.test.ts',
]

export default mergeConfig(
  viteConfig,
  defineConfig({
    test: {
      projects: [
        {
          extends: true,
          test: {
            name: 'unit',
            exclude: unitTestExcludedFiles,
          },
        },
        {
          extends: true,
          test: {
            name: 'app',
            include: appTestFiles,
            browser: chromiumBrowser(),
          },
        },
        {
          extends: true,
          plugins: [
            storybookTest({ configDir: path.join(dirname, '.storybook') }),
          ],
          test: {
            name: 'storybook',
            browser: chromiumBrowser(),
            setupFiles: ['./.storybook/vitest.setup.ts'],
          },
        },
      ],
    },
  }),
)
