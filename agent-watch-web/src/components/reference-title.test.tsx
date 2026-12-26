import { renderToStaticMarkup } from 'react-dom/server'
import { expect, it, vi } from 'vitest'

import { ReferenceTitle } from '#components/reference-title'

const sessionId = '33333333-3333-4333-8333-333333333333'

it('shows a URL to a card of the titled session without the session ID', () => {
  vi.stubGlobal('window', {
    location: { href: 'https://watch.example.test/' },
  })

  const html = renderToStaticMarkup(
    <ReferenceTitle writerId={sessionId}>
      {`See [#4](?session=${sessionId}&message=proposal-4)`}
    </ReferenceTitle>,
  )
  vi.unstubAllGlobals()

  expect(html).toBe(
    '<span class="markdown-message markdown-title">See proposal-4</span>',
  )
})

it('shows inline code that is one reference as its ID', () => {
  const html = renderToStaticMarkup(
    <ReferenceTitle writerId={sessionId}>
      {`\`tq-2048\`, \`${sessionId}\`, \`proposal-4\` and \`todo-2\``}
    </ReferenceTitle>,
  )

  expect(html).toBe(
    '<span class="markdown-message markdown-title">tq-2048, 33333333, proposal-4 and todo-2</span>',
  )
})

it.each([
  {
    name: 'inline code and a file path',
    title: '`retry()` in `src/notify/retry.ts:12`',
    body: '<code>retry()</code> in <code>src/notify/retry.ts:12</code>',
  },
  {
    name: 'a GitHub URL followed by Japanese',
    title: 'https://github.com/sample-org/example-service/pull/2061を見る',
    body: 'sample-org/example-service#2061を見る',
  },
  {
    name: 'the same GitHub URL twice',
    title:
      'https://github.com/sample-org/example-service/issues/2050 and https://github.com/sample-org/example-service/issues/2050',
    body: 'sample-org/example-service#2050 and sample-org/example-service#2050',
  },
  {
    name: 'references written as IDs',
    title: `tq-2048, sample-org/example-service#2061, proposal-4, todo-2 and ${sessionId}/proposal-1`,
    body: `tq-2048, sample-org/example-service#2061, proposal-4, todo-2 and ${sessionId}/proposal-1`,
  },
  {
    name: 'a session ID',
    title: `Ask ${sessionId}`,
    body: 'Ask 33333333',
  },
  {
    name: 'ordinary links',
    title:
      '[the guide](https://example.test/guide) at https://example.test/page',
    body: 'the guide at https://example.test/page',
  },
  {
    name: 'a GitHub link labeled with its number',
    title:
      '[#2061](https://github.com/sample-org/example-service/pull/2061) is open',
    body: 'sample-org/example-service#2061 is open',
  },
  {
    name: 'a GitHub link whose label says more',
    title:
      '[the retry change](https://github.com/sample-org/example-service/pull/2061)',
    body: 'the retry change sample-org/example-service#2061',
  },
  {
    name: 'a task URL and a link to a task',
    title:
      'https://tq.fohte.net/tasks/2048 and [#2049](https://tq.fohte.net/tasks/2049)',
    body: 'tq-2048 and tq-2049',
  },
  {
    name: 'a link to a task UUID',
    title:
      '[#2049](https://tq.fohte.net/tasks/0198c0de-0000-7000-8000-00000000000a)',
    body: '#2049',
  },
  {
    name: 'a command',
    title: '`! ls`',
    body: '<code>! ls</code>',
  },
  { name: 'an ordered list', title: '1. foo', body: '1. foo' },
  { name: 'a heading', title: '# foo', body: '# foo' },
])('shows $name in a title with nothing to press', ({ title, body }) => {
  expect(renderToStaticMarkup(<ReferenceTitle>{title}</ReferenceTitle>)).toBe(
    `<span class="markdown-message markdown-title">${body}</span>`,
  )
})
