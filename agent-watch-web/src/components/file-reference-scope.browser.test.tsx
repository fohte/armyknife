import '#index.css'

import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { page, userEvent } from 'vitest/browser'

import { ConversationMessageRow } from '#components/conversation-message-row'
import { retrySource } from '#components/file-story-fixtures.test'
import { ReferencedFilesProvider } from '#referenced-files-provider'

let container: HTMLDivElement
let root: Root

beforeEach(() => {
  vi.stubGlobal('fetch', (url: string) =>
    Promise.resolve(
      new Response(
        JSON.stringify(
          url === '/api/references'
            ? {
                sessions: [],
                files: [
                  { session_id: 'session-a', path: 'src/notify/retry.ts' },
                ],
              }
            : { content: retrySource },
        ),
      ),
    ),
  )
  container = document.createElement('div')
  document.body.append(container)
  root = createRoot(container)
})

afterEach(() => {
  root.unmount()
  container.remove()
  vi.unstubAllGlobals()
})

const texts = (selector: string) =>
  [...container.querySelectorAll(selector)].map(
    (element) => element.textContent,
  )

function shown() {
  return {
    links: texts('.reference-link'),
    codes: texts('.markdown-message code'),
    excerptLines: texts('.file-view[data-form="inline"] .file-view-number'),
    wholeFile: document.querySelector('.file-overlay') !== null,
  }
}

it('links a file that was found and opens it under the message and over it', async () => {
  root.render(
    <ReferencedFilesProvider>
      <ConversationMessageRow
        actions={null}
        actionsReady={false}
        isMobile={false}
        message={{
          type: 'assistant',
          text: 'Compare `src/notify/retry.ts:12` with `origin/master`.',
        }}
        pendingAction={null}
        openInTerminalStatus={null}
        onAction={() => Promise.resolve(false)}
        onOpenInTerminal={() => undefined}
        onSelectSession={() => undefined}
        sessionEngine="claude"
        sessionId="session-a"
      />
    </ReferencedFilesProvider>,
  )
  const closed = {
    links: ['src/notify/retry.ts:12'],
    codes: ['origin/master'],
    excerptLines: [],
    wholeFile: false,
  }
  const opened = {
    ...closed,
    excerptLines: ['9', '10', '11', '12', '13', '14', '15'],
  }
  await expect.poll(shown).toEqual(closed)
  const link = page.getByRole('link', { name: 'src/notify/retry.ts:12' })

  await userEvent.click(link)
  await expect.poll(shown).toEqual(opened)

  await userEvent.click(
    page.getByRole('button', { name: 'Open the whole file' }),
  )
  await expect.poll(shown).toEqual({ ...opened, wholeFile: true })

  await userEvent.keyboard('{Escape}')
  await expect.poll(shown).toEqual(opened)

  await userEvent.click(link)
  await expect.poll(shown).toEqual(closed)
})
