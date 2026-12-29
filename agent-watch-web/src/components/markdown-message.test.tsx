import { renderToStaticMarkup } from 'react-dom/server'
import { expect, it } from 'vitest'

import { MarkdownCommandContextProvider } from '#components/markdown-command-context'
import { MarkdownMessage } from '#components/markdown-message'
import { TitleReferences } from '#components/title-reference-fixtures.test'

function renderWithReferences(markdown: string) {
  return renderToStaticMarkup(
    <TitleReferences>
      <MarkdownMessage>{markdown}</MarkdownMessage>
    </TitleReferences>,
  )
}

it.each([
  { name: 'a bare URL', markdown: 'see https://tq.fohte.net/tasks/2048' },
  {
    name: 'a link labeled with its number',
    markdown: 'see [#2048](https://tq.fohte.net/tasks/2048)',
  },
])('shows $name of a task as the bare reference', ({ markdown }) => {
  expect(renderWithReferences(markdown)).toBe(
    renderWithReferences('see tq-2048'),
  )
})

function renderMessage(
  markdown: string,
  className?: string,
  imageSources?: Readonly<Record<string, string | null>>,
  unmappedImagePathsAreLocal?: boolean,
) {
  const props = {
    ...(className === undefined ? {} : { className }),
    ...(imageSources === undefined ? {} : { imageSources }),
    ...(unmappedImagePathsAreLocal === undefined
      ? {}
      : { unmappedImagePathsAreLocal }),
  }
  return renderToStaticMarkup(
    <MarkdownMessage {...props}>{markdown}</MarkdownMessage>,
  )
}

it('renders common markdown and GFM as semantic elements', () => {
  const html = renderMessage(
    `## Summary

Use \`retry()\` with the [guide](https://example.com/guide).
First line
Second line

- Retry transient failures
- Stop after three attempts

| Attempt | Delay |
| --- | --- |
| 1 | 100 ms |

~~~rust
const maxPreviewItems = 7;
~~~`,
    'chat-user-message',
  )

  const expected = [
    '<div class="markdown-message chat-user-message"><h2>Summary</h2>',
    '<p>Use <code>retry()</code> with the <a href="https://example.com/guide" target="_blank" rel="noopener noreferrer">guide</a>.',
    'First line',
    'Second line</p>',
    '<ul>',
    '<li>Retry transient failures</li>',
    '<li>Stop after three attempts</li>',
    '</ul>',
    '<table><thead><tr><th>Attempt</th><th>Delay</th></tr></thead><tbody><tr><td>1</td><td>100 ms</td></tr></tbody></table>',
    '<div class="syntax-code-block-container"><div class="syntax-code-block-toolbar"><span class="syntax-code-block-language">rust</span><div class="syntax-code-block-actions"><button class="syntax-code-block-copy-button" type="button" aria-label="Copy code" title="Copy code"><svg xmlns="http://www.w3.org/2000/svg" width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="lucide lucide-copy" aria-hidden="true"><rect width="14" height="14" x="8" y="8" rx="2" ry="2"></rect><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"></path></svg>Copy</button></div></div><pre class="syntax-code-block" data-language="rust"><code class="language-rust">const maxPreviewItems = 7;',
    '</code></pre></div></div>',
  ].join(String.fromCharCode(10))

  expect(html).toBe(expected)
})

it('renders markdown images with the shared conversation image treatment', () => {
  expect(
    renderMessage('![Sample screenshot](/api/images/fixture-image.png)'),
  ).toBe(
    '<div class="markdown-message"><p><button class="image-lightbox-trigger" type="button" aria-label="Enlarge Sample screenshot"><img class="chat-user-image" src="/api/images/fixture-image.png" alt="Sample screenshot" loading="lazy" decoding="async"/></button></p></div>',
  )
})

it('shows unavailable for an unmapped local image by default', () => {
  expect(renderMessage('![](/Users/guest/screenshot.png)')).toBe(
    '<div class="markdown-message"><p><span class="markdown-image-unavailable">Cannot display: /Users/guest/screenshot.png</span></p></div>',
  )
})

it('keeps standalone root-relative image URLs', () => {
  expect(renderMessage('![Sample](/fixture-illustration.png)')).toBe(
    '<div class="markdown-message"><p><button class="image-lightbox-trigger" type="button" aria-label="Enlarge Sample"><img class="chat-user-image" src="/fixture-illustration.png" alt="Sample" loading="lazy" decoding="async"/></button></p></div>',
  )
})

it('keeps nested root-relative asset URLs', () => {
  expect(renderMessage('![Sample](/assets/diagram.png)')).toBe(
    '<div class="markdown-message"><p><button class="image-lightbox-trigger" type="button" aria-label="Enlarge Sample"><img class="chat-user-image" src="/assets/diagram.png" alt="Sample" loading="lazy" decoding="async"/></button></p></div>',
  )
})

it('uses the server source for a copied assistant image', () => {
  expect(
    renderMessage('![](/tmp/fixture.png)', undefined, {
      '/tmp/fixture.png':
        '/api/sessions/fixture-session/answer-images/fixture-key',
    }),
  ).toBe(
    '<div class="markdown-message"><p><button class="image-lightbox-trigger" type="button" aria-label="Enlarge image"><img class="chat-user-image" src="/api/sessions/fixture-session/answer-images/fixture-key" alt="" loading="lazy" decoding="async"/></button></p></div>',
  )
})

it('matches copied assistant images with spaces and non-ASCII path characters', () => {
  const path = '/tmp/画像 samples/final image.png'
  expect(
    renderMessage(`![](<${path}>)`, undefined, {
      [path]: '/api/sessions/fixture-session/answer-images/fixture-key',
    }),
  ).toBe(
    '<div class="markdown-message"><p><button class="image-lightbox-trigger" type="button" aria-label="Enlarge image"><img class="chat-user-image" src="/api/sessions/fixture-session/answer-images/fixture-key" alt="" loading="lazy" decoding="async"/></button></p></div>',
  )
})

const escapedPath = String.raw`/tmp/fixture\(v1\).png`

it.each([
  [
    'a Markdown escape is not mapped',
    `![](<${escapedPath}>)`,
    '/tmp/fixture(v1).png',
  ],
  [
    'a reference image is not mapped',
    '![fixture][sample-image]\n\n[sample-image]: </tmp/fixture.png>',
    '/tmp/fixture.png',
  ],
])('shows unavailable local images when %s', (_name, markdown, src) => {
  expect(renderMessage(markdown, undefined, {}, true)).toBe(
    `<div class="markdown-message"><p><span class="markdown-image-unavailable">Cannot display: ${src}</span></p></div>`,
  )
})

it('shows an unavailable message for an ineligible assistant image', () => {
  expect(
    renderMessage('![](/tmp/fixture.txt)', undefined, {
      '/tmp/fixture.txt': null,
    }),
  ).toBe(
    '<div class="markdown-message"><p><span class="markdown-image-unavailable">Cannot display: /tmp/fixture.txt</span></p></div>',
  )
})

it.each([
  [
    'a matched unavailable path',
    { '/tmp/画像 samples/final image.png': null },
    '/tmp/画像 samples/final image.png',
    '<div class="markdown-message"><p><span class="markdown-image-unavailable">Cannot display: /tmp/画像 samples/final image.png</span></p></div>',
  ],
  [
    'an unmatched path',
    {},
    '/tmp/画像 samples/final image.png',
    '<div class="markdown-message"><p><span class="markdown-image-unavailable">Cannot display: /tmp/画像 samples/final image.png</span></p></div>',
  ],
  [
    'a matched path containing a literal percent sequence',
    { '/tmp/fixture%20name.png': null },
    '/tmp/fixture%20name.png',
    '<div class="markdown-message"><p><span class="markdown-image-unavailable">Cannot display: /tmp/fixture%20name.png</span></p></div>',
  ],
])('shows the original path for %s', (_name, imageSources, path, expected) => {
  expect(renderMessage(`![](<${path}>)`, undefined, imageSources, true)).toBe(
    expected,
  )
})

it('keeps untagged fenced code in a preformatted block', () => {
  const html = renderMessage(`~~~
set VALUE=preview
~~~`)

  expect(html).toBe(
    '<div class="markdown-message"><div class="syntax-code-block-container"><div class="syntax-code-block-toolbar"><span class="syntax-code-block-language">text</span><div class="syntax-code-block-actions"><button class="syntax-code-block-copy-button" type="button" aria-label="Copy code" title="Copy code"><svg xmlns="http://www.w3.org/2000/svg" width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="lucide lucide-copy" aria-hidden="true"><rect width="14" height="14" x="8" y="8" rx="2" ry="2"></rect><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"></path></svg>Copy</button></div></div><pre class="syntax-code-block" data-language="text"><code class="language-text">set VALUE=preview\n</code></pre></div></div>',
  )
})

it('shows a copy toolbar for every fenced code block', () => {
  const html = renderToStaticMarkup(
    <MarkdownMessage>{'~~~text\nsample\n~~~'}</MarkdownMessage>,
  )

  expect(html).toBe(
    '<div class="markdown-message"><div class="syntax-code-block-container"><div class="syntax-code-block-toolbar"><span class="syntax-code-block-language">text</span><div class="syntax-code-block-actions"><button class="syntax-code-block-copy-button" type="button" aria-label="Copy code" title="Copy code"><svg xmlns="http://www.w3.org/2000/svg" width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="lucide lucide-copy" aria-hidden="true"><rect width="14" height="14" x="8" y="8" rx="2" ry="2"></rect><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"></path></svg>Copy</button></div></div><pre class="syntax-code-block" data-language="text"><code class="language-text">sample\n</code></pre></div></div>',
  )
})

it('keeps raw HTML as text and blocks unsafe link protocols', () => {
  const html = renderMessage(
    '<img src=x onerror=alert(1)> <script>alert(1)</script> [unsafe](javascript:alert(1))',
  )

  expect(html).toBe(
    '<div class="markdown-message"><p>&lt;img src=x onerror=alert(1)&gt; &lt;script&gt;alert(1)&lt;/script&gt; <a href="" target="_blank" rel="noopener noreferrer">unsafe</a></p></div>',
  )
})

it('renders details and summary while keeping other raw HTML as text', () => {
  const html = renderMessage(`<details open>
<summary>Additional information</summary>

Body content is parsed as Markdown. http://example.com/日本語

<img src=x onerror=alert(1)>

<script>alert(1)</script>
</details>`)

  expect(html).toBe(
    '<div class="markdown-message"><div class="markdown-details"><button aria-expanded="true" class="markdown-details-summary" type="button"><svg aria-hidden="true" class="markdown-details-chevron" data-expanded="true" viewBox="0 0 10 10"><path d="M2 1l6 4-6 4z" fill="currentColor"></path></svg><span class="markdown-details-summary-content">Additional information</span></button><div class="markdown-details-body"><p>Body content is parsed as Markdown. <a href="http://example.com/" target="_blank" rel="noopener noreferrer">http://example.com/</a>日本語</p>&lt;img src=x onerror=alert(1)&gt;&lt;script&gt;alert(1)&lt;/script&gt;</div></div></div>',
  )
})

it('renders an inline summary on the details opening line', () => {
  const html = renderMessage(
    '<details open><summary>Inline summary</summary>\nBody content\n</details>',
  )

  expect(html).toBe(
    '<div class="markdown-message"><div class="markdown-details"><button aria-expanded="true" class="markdown-details-summary" type="button"><svg aria-hidden="true" class="markdown-details-chevron" data-expanded="true" viewBox="0 0 10 10"><path d="M2 1l6 4-6 4z" fill="currentColor"></path></svg><span class="markdown-details-summary-content">Inline summary</span></button><div class="markdown-details-body"><p>Body content</p></div></div></div>',
  )
})

it.each([
  {
    name: 'a list item',
    markdown: `- Before

  <details open>
  <summary>List details</summary>

  List body
  </details>`,
    expected: [
      '<div class="markdown-message"><ul>',
      '<li>',
      '<p>Before</p>',
      '<div class="markdown-details"><button aria-expanded="true" class="markdown-details-summary" type="button"><svg aria-hidden="true" class="markdown-details-chevron" data-expanded="true" viewBox="0 0 10 10"><path d="M2 1l6 4-6 4z" fill="currentColor"></path></svg><span class="markdown-details-summary-content">List details</span></button><div class="markdown-details-body"><p>List body</p></div></div>',
      '</li>',
      '</ul></div>',
    ].join(String.fromCharCode(10)),
  },
  {
    name: 'a blockquote',
    markdown: `> Before
>
> <details open><summary>Quoted details</summary>
>
> Quoted body
> </details>`,
    expected: [
      '<div class="markdown-message"><blockquote>',
      '<p>Before</p>',
      '<div class="markdown-details"><button aria-expanded="true" class="markdown-details-summary" type="button"><svg aria-hidden="true" class="markdown-details-chevron" data-expanded="true" viewBox="0 0 10 10"><path d="M2 1l6 4-6 4z" fill="currentColor"></path></svg><span class="markdown-details-summary-content">Quoted details</span></button><div class="markdown-details-body"><p>Quoted body</p></div></div>',
      '</blockquote></div>',
    ].join(String.fromCharCode(10)),
  },
])('renders details contained in $name', ({ markdown, expected }) => {
  expect(renderMessage(markdown)).toBe(expected)
})

it('keeps details that close outside their list item as text once', () => {
  expect(
    renderMessage(`- Before
  <details>
  <summary>Split details</summary>
  Body

</details>`),
  ).toBe(
    [
      '<div class="markdown-message"><ul>',
      '<li>Before',
      '&lt;details&gt;',
      '&lt;summary&gt;Split details&lt;/summary&gt;',
      'Body',
      '</li>',
      '</ul>',
      '&lt;/details&gt;</div>',
    ].join(String.fromCharCode(10)),
  )
})

it('keeps details as text when content precedes the summary', () => {
  expect(
    renderMessage(`<details>
foo
<summary>Summary</summary>

Body
</details>`),
  ).toBe(
    [
      '<div class="markdown-message">&lt;details&gt;',
      'foo',
      '&lt;summary&gt;Summary&lt;/summary&gt;',
      '<p>Body</p>',
      '&lt;/details&gt;</div>',
    ].join(String.fromCharCode(10)),
  )
})

it('renders Markdown after an unsupported details block normally', () => {
  expect(
    renderMessage(`<details>
foo
</details>[guide](https://example.com)`),
  ).toBe(
    [
      '<div class="markdown-message">&lt;details&gt;',
      'foo',
      '&lt;/details&gt;',
      '<p><a href="https://example.com" target="_blank" rel="noopener noreferrer">guide</a></p></div>',
    ].join(String.fromCharCode(10)),
  )
})

it.each([
  {
    name: 'a list item',
    markdown: `- <details>
  foo
  <summary>Summary</summary>

  Body
  </details>`,
    expected: [
      '<div class="markdown-message"><ul>',
      '<li>',
      '&lt;details&gt;',
      'foo',
      '&lt;summary&gt;Summary&lt;/summary&gt;',
      '<p>Body</p>',
      '&lt;/details&gt;',
      '</li>',
      '</ul></div>',
    ].join(String.fromCharCode(10)),
  },
  {
    name: 'a blockquote',
    markdown: `> <details>
> foo
> <summary>Summary</summary>
>
> Body
> </details>`,
    expected: [
      '<div class="markdown-message"><blockquote>',
      '&lt;details&gt;',
      'foo',
      '&lt;summary&gt;Summary&lt;/summary&gt;',
      '<p>Body</p>',
      '&lt;/details&gt;',
      '</blockquote></div>',
    ].join(String.fromCharCode(10)),
  },
])(
  'keeps content before a summary as text in $name',
  ({ markdown, expected }) => {
    expect(renderMessage(markdown)).toBe(expected)
  },
)

it('keeps unsafe summary HTML as text', () => {
  expect(
    renderMessage(
      '<details open><summary><img src=x onerror=alert(1)></summary>\n\nBody\n</details>',
    ),
  ).toBe(
    '<div class="markdown-message"><div class="markdown-details"><button aria-expanded="true" class="markdown-details-summary" type="button"><svg aria-hidden="true" class="markdown-details-chevron" data-expanded="true" viewBox="0 0 10 10"><path d="M2 1l6 4-6 4z" fill="currentColor"></path></svg><span class="markdown-details-summary-content">&lt;img src=x onerror=alert(1)&gt;</span></button><div class="markdown-details-body"><p>Body</p></div></div></div>',
  )
})

it('keeps comments visible between text in a details summary', () => {
  expect(
    renderMessage(`<details open><summary>Before <!-- note --> after</summary>

Body
</details>`),
  ).toBe(
    '<div class="markdown-message"><div class="markdown-details"><button aria-expanded="true" class="markdown-details-summary" type="button"><svg aria-hidden="true" class="markdown-details-chevron" data-expanded="true" viewBox="0 0 10 10"><path d="M2 1l6 4-6 4z" fill="currentColor"></path></svg><span class="markdown-details-summary-content">Before &lt;!-- note --&gt; after</span></button><div class="markdown-details-body"><p>Body</p></div></div></div>',
  )
})

it('renders nested details with both opening tags on the same line', () => {
  expect(
    renderMessage(`<details open><summary>Outer</summary><details open><summary>Inner</summary>
Inner body
</details></details>`),
  ).toBe(
    '<div class="markdown-message"><div class="markdown-details"><button aria-expanded="true" class="markdown-details-summary" type="button"><svg aria-hidden="true" class="markdown-details-chevron" data-expanded="true" viewBox="0 0 10 10"><path d="M2 1l6 4-6 4z" fill="currentColor"></path></svg><span class="markdown-details-summary-content">Outer</span></button><div class="markdown-details-body"><div class="markdown-details"><button aria-expanded="true" class="markdown-details-summary" type="button"><svg aria-hidden="true" class="markdown-details-chevron" data-expanded="true" viewBox="0 0 10 10"><path d="M2 1l6 4-6 4z" fill="currentColor"></path></svg><span class="markdown-details-summary-content">Inner</span></button><div class="markdown-details-body"><p>Inner body</p></div></div></div></div></div>',
  )
})

it.each([
  {
    name: 'a nested block without a blank line',
    markdown: `<details open>
<summary>Outer</summary>

<details>
inner
</details>
</details>`,
    body: ['&lt;details&gt;', 'inner', '&lt;/details&gt;'].join(
      String.fromCharCode(10),
    ),
  },
  {
    name: 'a nested block whose body spans HTML groups',
    markdown: `<details open>
<summary>Outer</summary>

<details>
inner

more
</details>
</details>`,
    body:
      ['&lt;details&gt;', 'inner'].join(String.fromCharCode(10)) +
      '<p>more</p>&lt;/details&gt;',
  },
])('preserves unsupported nested details in $name', ({ markdown, body }) => {
  const expected = `<div class="markdown-message"><div class="markdown-details"><button aria-expanded="true" class="markdown-details-summary" type="button"><svg aria-hidden="true" class="markdown-details-chevron" data-expanded="true" viewBox="0 0 10 10"><path d="M2 1l6 4-6 4z" fill="currentColor"></path></svg><span class="markdown-details-summary-content">Outer</span></button><div class="markdown-details-body">${body}</div></div></div>`

  expect(renderMessage(markdown)).toBe(expected)
})

it.each([
  {
    name: 'a heading',
    markdown: `<details>
<summary>Context</summary>

Hidden context
</details>
## Next heading`,
    expected: [
      '<div class="markdown-message"><div class="markdown-details"><button aria-expanded="false" class="markdown-details-summary" type="button"><svg aria-hidden="true" class="markdown-details-chevron" viewBox="0 0 10 10"><path d="M2 1l6 4-6 4z" fill="currentColor"></path></svg><span class="markdown-details-summary-content">Context</span></button></div>',
      '<h2>Next heading</h2></div>',
    ].join(String.fromCharCode(10)),
  },
  {
    name: 'inline text',
    markdown: `<details open>
<summary>Context</summary>
Hidden context
</details>Visible text`,
    expected: [
      '<div class="markdown-message"><div class="markdown-details"><button aria-expanded="true" class="markdown-details-summary" type="button"><svg aria-hidden="true" class="markdown-details-chevron" data-expanded="true" viewBox="0 0 10 10"><path d="M2 1l6 4-6 4z" fill="currentColor"></path></svg><span class="markdown-details-summary-content">Context</span></button><div class="markdown-details-body"><p>Hidden context</p></div></div>',
      '<p>Visible text</p></div>',
    ].join(String.fromCharCode(10)),
  },
  {
    name: 'a non-ASCII autolink',
    markdown: `<details open>
<summary>Context</summary>
Hidden context
</details>http://example.com/日本語 説明`,
    expected: [
      '<div class="markdown-message"><div class="markdown-details"><button aria-expanded="true" class="markdown-details-summary" type="button"><svg aria-hidden="true" class="markdown-details-chevron" data-expanded="true" viewBox="0 0 10 10"><path d="M2 1l6 4-6 4z" fill="currentColor"></path></svg><span class="markdown-details-summary-content">Context</span></button><div class="markdown-details-body"><p>Hidden context</p></div></div>',
      '<p><a href="http://example.com/" target="_blank" rel="noopener noreferrer">http://example.com/</a>日本語 説明</p></div>',
    ].join(String.fromCharCode(10)),
  },
  {
    name: 'a non-ASCII autolink in a blockquote',
    markdown: `> <details open>
> <summary>Context</summary>
> http://example.com/日本語 説明
> </details>`,
    expected: [
      '<div class="markdown-message"><blockquote>',
      '<div class="markdown-details"><button aria-expanded="true" class="markdown-details-summary" type="button"><svg aria-hidden="true" class="markdown-details-chevron" data-expanded="true" viewBox="0 0 10 10"><path d="M2 1l6 4-6 4z" fill="currentColor"></path></svg><span class="markdown-details-summary-content">Context</span></button><div class="markdown-details-body"><p><a href="http://example.com/" target="_blank" rel="noopener noreferrer">http://example.com/</a>日本語 説明</p></div></div>',
      '</blockquote></div>',
    ].join(String.fromCharCode(10)),
  },
  {
    name: 'a second details block',
    markdown: `<details>
<summary>First section</summary>
First body
</details>
<details>
<summary>Second section</summary>
Second body
</details>`,
    expected: [
      '<div class="markdown-message"><div class="markdown-details"><button aria-expanded="false" class="markdown-details-summary" type="button"><svg aria-hidden="true" class="markdown-details-chevron" viewBox="0 0 10 10"><path d="M2 1l6 4-6 4z" fill="currentColor"></path></svg><span class="markdown-details-summary-content">First section</span></button></div>',
      '<div class="markdown-details"><button aria-expanded="false" class="markdown-details-summary" type="button"><svg aria-hidden="true" class="markdown-details-chevron" viewBox="0 0 10 10"><path d="M2 1l6 4-6 4z" fill="currentColor"></path></svg><span class="markdown-details-summary-content">Second section</span></button></div></div>',
    ].join(String.fromCharCode(10)),
  },
])('preserves $name after details', ({ markdown, expected }) => {
  expect(renderMessage(markdown)).toBe(expected)
})

it.each([
  {
    name: 'a reference defined outside the block',
    markdown: `<details open>
<summary>References</summary>

See the [guide][shared-guide].
</details>

[shared-guide]: https://example.com/guide`,
    expected:
      '<div class="markdown-message"><div class="markdown-details"><button aria-expanded="true" class="markdown-details-summary" type="button"><svg aria-hidden="true" class="markdown-details-chevron" data-expanded="true" viewBox="0 0 10 10"><path d="M2 1l6 4-6 4z" fill="currentColor"></path></svg><span class="markdown-details-summary-content">References</span></button><div class="markdown-details-body"><p>See the <a href="https://example.com/guide" target="_blank" rel="noopener noreferrer">guide</a>.</p></div></div></div>',
  },
  {
    name: 'a reference defined immediately after the summary',
    markdown: `<details open>
<summary>References</summary>
[shared-guide]: https://example.com/hidden

Body
</details>

See the [guide][shared-guide].`,
    expected: [
      '<div class="markdown-message"><div class="markdown-details"><button aria-expanded="true" class="markdown-details-summary" type="button"><svg aria-hidden="true" class="markdown-details-chevron" data-expanded="true" viewBox="0 0 10 10"><path d="M2 1l6 4-6 4z" fill="currentColor"></path></svg><span class="markdown-details-summary-content">References</span></button><div class="markdown-details-body"><p>Body</p></div></div>',
      '<p>See the <a href="https://example.com/hidden" target="_blank" rel="noopener noreferrer">guide</a>.</p></div>',
    ].join(String.fromCharCode(10)),
  },
  {
    name: 'a reference after details inside a blockquote',
    markdown: `> <details open>
> <summary>References</summary>
> [shared-guide]: https://example.com/quoted
>
> Body
> </details>
>
> See the [guide][shared-guide].`,
    expected: [
      '<div class="markdown-message"><blockquote>',
      '<div class="markdown-details"><button aria-expanded="true" class="markdown-details-summary" type="button"><svg aria-hidden="true" class="markdown-details-chevron" data-expanded="true" viewBox="0 0 10 10"><path d="M2 1l6 4-6 4z" fill="currentColor"></path></svg><span class="markdown-details-summary-content">References</span></button><div class="markdown-details-body"><p>Body</p></div></div>',
      '<p>See the <a href="https://example.com/quoted" target="_blank" rel="noopener noreferrer">guide</a>.</p>',
      '</blockquote></div>',
    ].join(String.fromCharCode(10)),
  },
  {
    name: 'a reference after details inside a list item',
    markdown: `- <details open>
  <summary>References</summary>
  [shared-guide]: https://example.com/list

  Body
  </details>

  See the [guide][shared-guide].`,
    expected: [
      '<div class="markdown-message"><ul>',
      '<li>',
      '<div class="markdown-details"><button aria-expanded="true" class="markdown-details-summary" type="button"><svg aria-hidden="true" class="markdown-details-chevron" data-expanded="true" viewBox="0 0 10 10"><path d="M2 1l6 4-6 4z" fill="currentColor"></path></svg><span class="markdown-details-summary-content">References</span></button><div class="markdown-details-body"><p>Body</p></div></div>',
      '<p>See the <a href="https://example.com/list" target="_blank" rel="noopener noreferrer">guide</a>.</p>',
      '</li>',
      '</ul></div>',
    ].join(String.fromCharCode(10)),
  },
  {
    name: 'source order for duplicate definitions',
    markdown: `[shared-guide]: https://example.com/outside

<details open>
<summary>References</summary>

See the [guide][shared-guide].

[shared-guide]: https://example.com/inside
</details>`,
    expected:
      '<div class="markdown-message"><div class="markdown-details"><button aria-expanded="true" class="markdown-details-summary" type="button"><svg aria-hidden="true" class="markdown-details-chevron" data-expanded="true" viewBox="0 0 10 10"><path d="M2 1l6 4-6 4z" fill="currentColor"></path></svg><span class="markdown-details-summary-content">References</span></button><div class="markdown-details-body"><p>See the <a href="https://example.com/outside" target="_blank" rel="noopener noreferrer">guide</a>.</p></div></div></div>',
  },
  {
    name: 'a summary reference defined in the body',
    markdown: `<details open>
<summary>See the [guide][shared-guide]</summary>

[shared-guide]: https://example.com/summary

Body
</details>`,
    expected:
      '<div class="markdown-message"><div class="markdown-details"><button aria-expanded="true" class="markdown-details-summary" type="button"><svg aria-hidden="true" class="markdown-details-chevron" data-expanded="true" viewBox="0 0 10 10"><path d="M2 1l6 4-6 4z" fill="currentColor"></path></svg><span class="markdown-details-summary-content">See the <a href="https://example.com/summary" target="_blank" rel="noopener noreferrer">guide</a></span></button><div class="markdown-details-body"><p>Body</p></div></div></div>',
  },
  {
    name: 'an outer-body reference inside nested details',
    markdown: `<details open>
<summary>Outer</summary>

[shared-guide]: https://example.com/nested

<details open>
<summary>Inner</summary>

See the [guide][shared-guide].
</details>
</details>`,
    expected:
      '<div class="markdown-message"><div class="markdown-details"><button aria-expanded="true" class="markdown-details-summary" type="button"><svg aria-hidden="true" class="markdown-details-chevron" data-expanded="true" viewBox="0 0 10 10"><path d="M2 1l6 4-6 4z" fill="currentColor"></path></svg><span class="markdown-details-summary-content">Outer</span></button><div class="markdown-details-body"><div class="markdown-details"><button aria-expanded="true" class="markdown-details-summary" type="button"><svg aria-hidden="true" class="markdown-details-chevron" data-expanded="true" viewBox="0 0 10 10"><path d="M2 1l6 4-6 4z" fill="currentColor"></path></svg><span class="markdown-details-summary-content">Inner</span></button><div class="markdown-details-body"><p>See the <a href="https://example.com/nested" target="_blank" rel="noopener noreferrer">guide</a>.</p></div></div></div></div></div>',
  },
])('resolves $name', ({ markdown, expected }) => {
  expect(renderMessage(markdown)).toBe(expected)
})

it('preserves indentation in a leading code block inside details', () => {
  expect(
    renderMessage(`<details open>
<summary>Command</summary>

    cargo build --locked
</details>`),
  ).toBe(
    '<div class="markdown-message"><div class="markdown-details"><button aria-expanded="true" class="markdown-details-summary" type="button"><svg aria-hidden="true" class="markdown-details-chevron" data-expanded="true" viewBox="0 0 10 10"><path d="M2 1l6 4-6 4z" fill="currentColor"></path></svg><span class="markdown-details-summary-content">Command</span></button><div class="markdown-details-body"><div class="syntax-code-block-container"><div class="syntax-code-block-toolbar"><span class="syntax-code-block-language">text</span><div class="syntax-code-block-actions"><button class="syntax-code-block-copy-button" type="button" aria-label="Copy code" title="Copy code"><svg xmlns="http://www.w3.org/2000/svg" width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="lucide lucide-copy" aria-hidden="true"><rect width="14" height="14" x="8" y="8" rx="2" ry="2"></rect><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"></path></svg>Copy</button></div></div><pre class="syntax-code-block" data-language="text"><code class="language-text">cargo build --locked\n</code></pre></div></div></div></div>',
  )
})

it('preserves all paragraphs in a details summary', () => {
  expect(
    renderMessage(`<details>
<summary>
First sentence.

Second sentence.
</summary>
</details>`),
  ).toBe(
    [
      '<div class="markdown-message"><div class="markdown-details"><button aria-expanded="false" class="markdown-details-summary" type="button"><svg aria-hidden="true" class="markdown-details-chevron" viewBox="0 0 10 10"><path d="M2 1l6 4-6 4z" fill="currentColor"></path></svg><span class="markdown-details-summary-content">First sentence.<br/>',
      'Second sentence.</span></button></div></div>',
    ].join(String.fromCharCode(10)),
  )
})

it.each([
  {
    name: 'the details tag is unclosed',
    markdown: '<details>\n<summary>Unclosed details</summary>\nBody',
    expected:
      '<div class="markdown-message">&lt;details&gt;\n&lt;summary&gt;Unclosed details&lt;/summary&gt;\nBody</div>',
  },
  {
    name: 'the details tag has an onclick attribute',
    markdown:
      '<details onclick="runUnsafe()">\n<summary>Unsafe details</summary>\nBody\n</details>',
    expected:
      '<div class="markdown-message">&lt;details onclick=&quot;runUnsafe()&quot;&gt;\n&lt;summary&gt;Unsafe details&lt;/summary&gt;\nBody\n&lt;/details&gt;</div>',
  },
  {
    name: 'the open details tag has an onclick attribute',
    markdown:
      '<details open onclick="runUnsafe()">\n<summary>Unsafe details</summary>\nBody\n</details>',
    expected:
      '<div class="markdown-message">&lt;details open onclick=&quot;runUnsafe()&quot;&gt;\n&lt;summary&gt;Unsafe details&lt;/summary&gt;\nBody\n&lt;/details&gt;</div>',
  },
  {
    name: 'the summary tag has a style attribute',
    markdown:
      '<details>\n<summary style="color: red">Styled summary</summary>\nBody\n</details>',
    expected:
      '<div class="markdown-message">&lt;details&gt;\n&lt;summary style=&quot;color: red&quot;&gt;Styled summary&lt;/summary&gt;\nBody\n&lt;/details&gt;</div>',
  },
])(
  'keeps unsupported or incomplete details HTML as text when $name',
  ({ markdown, expected }) => {
    expect(renderMessage(markdown)).toBe(expected)
  },
)

it('keeps closing details tags inside fenced and indented code blocks', () => {
  const html = renderMessage(`<details open>
<summary>Code samples</summary>

~~~
</details>
~~~

    </details>
    Still indented.

Still inside.
</details>`)

  expect(html).toBe(
    '<div class="markdown-message"><div class="markdown-details"><button aria-expanded="true" class="markdown-details-summary" type="button"><svg aria-hidden="true" class="markdown-details-chevron" data-expanded="true" viewBox="0 0 10 10"><path d="M2 1l6 4-6 4z" fill="currentColor"></path></svg><span class="markdown-details-summary-content">Code samples</span></button><div class="markdown-details-body"><div class="syntax-code-block-container"><div class="syntax-code-block-toolbar"><span class="syntax-code-block-language">text</span><div class="syntax-code-block-actions"><button class="syntax-code-block-copy-button" type="button" aria-label="Copy code" title="Copy code"><svg xmlns="http://www.w3.org/2000/svg" width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="lucide lucide-copy" aria-hidden="true"><rect width="14" height="14" x="8" y="8" rx="2" ry="2"></rect><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"></path></svg>Copy</button></div></div><pre class="syntax-code-block" data-language="text"><code class="language-text">&lt;/details&gt;\n</code></pre></div><div class="syntax-code-block-container"><div class="syntax-code-block-toolbar"><span class="syntax-code-block-language">text</span><div class="syntax-code-block-actions"><button class="syntax-code-block-copy-button" type="button" aria-label="Copy code" title="Copy code"><svg xmlns="http://www.w3.org/2000/svg" width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="lucide lucide-copy" aria-hidden="true"><rect width="14" height="14" x="8" y="8" rx="2" ry="2"></rect><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"></path></svg>Copy</button></div></div><pre class="syntax-code-block" data-language="text"><code class="language-text">&lt;/details&gt;\nStill indented.\n</code></pre></div><p>Still inside.</p></div></div></div>',
  )
})

it.each([
  {
    name: 'an inline code span',
    markdown: `<details open><summary>Code</summary>

\`</details>\`
Body
</details>`,
    expected: [
      '<div class="markdown-message"><div class="markdown-details"><button aria-expanded="true" class="markdown-details-summary" type="button"><svg aria-hidden="true" class="markdown-details-chevron" data-expanded="true" viewBox="0 0 10 10"><path d="M2 1l6 4-6 4z" fill="currentColor"></path></svg><span class="markdown-details-summary-content">Code</span></button><div class="markdown-details-body"><p><code>&lt;/details&gt;</code>',
      'Body</p></div></div></div>',
    ].join(String.fromCharCode(10)),
  },
  {
    name: 'a fenced code block immediately after the summary',
    markdown: `<details open>
<summary>Code</summary>
~~~
</details>
~~~
Still inside
</details>`,
    expected: [
      '<div class="markdown-message"><div class="markdown-details"><button aria-expanded="true" class="markdown-details-summary" type="button"><svg aria-hidden="true" class="markdown-details-chevron" data-expanded="true" viewBox="0 0 10 10"><path d="M2 1l6 4-6 4z" fill="currentColor"></path></svg><span class="markdown-details-summary-content">Code</span></button><div class="markdown-details-body"><div class="syntax-code-block-container"><div class="syntax-code-block-toolbar"><span class="syntax-code-block-language">text</span><div class="syntax-code-block-actions"><button class="syntax-code-block-copy-button" type="button" aria-label="Copy code" title="Copy code"><svg xmlns="http://www.w3.org/2000/svg" width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="lucide lucide-copy" aria-hidden="true"><rect width="14" height="14" x="8" y="8" rx="2" ry="2"></rect><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"></path></svg>Copy</button></div></div><pre class="syntax-code-block" data-language="text"><code class="language-text">&lt;/details&gt;',
      '</code></pre></div><p>Still inside</p></div></div></div>',
    ].join(String.fromCharCode(10)),
  },
  {
    name: 'a multiline code span interrupted by an HTML block',
    markdown: `<details open><summary>Code</summary>
\`
</details>
\`

Body
</details>`,
    expected: [
      '<div class="markdown-message"><div class="markdown-details"><button aria-expanded="true" class="markdown-details-summary" type="button"><svg aria-hidden="true" class="markdown-details-chevron" data-expanded="true" viewBox="0 0 10 10"><path d="M2 1l6 4-6 4z" fill="currentColor"></path></svg><span class="markdown-details-summary-content">Code</span></button><div class="markdown-details-body"><p>`</p></div></div>',
      '<p>`</p>',
      '<p>Body</p>',
      '&lt;/details&gt;</div>',
    ].join(String.fromCharCode(10)),
  },
])(
  'handles closing tags in $name according to CommonMark',
  ({ markdown, expected }) => {
    expect(renderMessage(markdown)).toBe(expected)
  },
)

it.each([
  {
    name: 'a comment',
    source: '<!-- </details> -->',
    escaped: '&lt;!-- &lt;/details&gt; --&gt;',
  },
  {
    name: 'a multiline comment',
    source: `<!--
</details>
-->`,
    escaped: ['&lt;!--', '&lt;/details&gt;', '--&gt;'].join(
      String.fromCharCode(10),
    ),
  },
  {
    name: 'a script element',
    source: '<script>const closingTag = "</details>";</script>',
    escaped:
      '&lt;script&gt;const closingTag = &quot;&lt;/details&gt;&quot;;&lt;/script&gt;',
  },
  {
    name: 'a style element',
    source: '<style>.example { content: "</details>"; }</style>',
    escaped:
      '&lt;style&gt;.example { content: &quot;&lt;/details&gt;&quot;; }&lt;/style&gt;',
  },
  {
    name: 'a pre element',
    source: `<pre>
</details>
</pre>`,
    escaped: ['&lt;pre&gt;', '&lt;/details&gt;', '&lt;/pre&gt;'].join(
      String.fromCharCode(10),
    ),
  },
  {
    name: 'a textarea element',
    source: `<textarea>
</details>
</textarea>`,
    escaped: ['&lt;textarea&gt;', '&lt;/details&gt;', '&lt;/textarea&gt;'].join(
      String.fromCharCode(10),
    ),
  },
])(
  'ignores closing details tags inside $name in the same HTML block',
  ({ source, escaped }) => {
    expect(
      renderMessage(`<details open>
<summary>Example</summary>
${source}
Hidden body content
</details>`),
    ).toBe(
      `<div class="markdown-message"><div class="markdown-details"><button aria-expanded="true" class="markdown-details-summary" type="button"><svg aria-hidden="true" class="markdown-details-chevron" data-expanded="true" viewBox="0 0 10 10"><path d="M2 1l6 4-6 4z" fill="currentColor"></path></svg><span class="markdown-details-summary-content">Example</span></button><div class="markdown-details-body">${escaped}<p>Hidden body content</p></div></div></div>`,
    )
  },
)

it('renders br tags as line breaks in paragraphs and table cells', () => {
  const html = renderMessage(
    `before<br>middle<BR/>after<br />last

| Content |
| --- |
| first<br>second<BR/>third<br />fourth |`,
  )

  expect(html).toBe(
    [
      '<div class="markdown-message"><p>before<br/>',
      'middle<br/>',
      'after<br/>',
      'last</p>',
      '<table><thead><tr><th>Content</th></tr></thead><tbody><tr><td>first<br/>',
      'second<br/>',
      'third<br/>',
      'fourth</td></tr></tbody></table></div>',
    ].join(String.fromCharCode(10)),
  )
})

it('trims non-ASCII text from automatic links and preserves explicit links', () => {
  const html = renderMessage(
    'http://localhost:43127。承認後に処理する [http://localhost:43127。承認後に処理する](http://localhost:43127。承認後に処理する) and http://example.com and http://example.com/日本語',
  )

  expect(html).toBe(
    '<div class="markdown-message"><p><a href="http://localhost:43127" target="_blank" rel="noopener noreferrer">http://localhost:43127</a>。承認後に処理する <a href="http://localhost:43127%E3%80%82%E6%89%BF%E8%AA%8D%E5%BE%8C%E3%81%AB%E5%87%A6%E7%90%86%E3%81%99%E3%82%8B" target="_blank" rel="noopener noreferrer">http://localhost:43127。承認後に処理する</a> and <a href="http://example.com" target="_blank" rel="noopener noreferrer">http://example.com</a> and <a href="http://example.com/" target="_blank" rel="noopener noreferrer">http://example.com/</a>日本語</p></div>',
  )
})

it('makes a marked inline command of an agent pressable as a whole', () => {
  const html = renderToStaticMarkup(
    <MarkdownMessage sessionId="sample-session">
      {'Run `! printf safe`.'}
    </MarkdownMessage>,
  )

  expect(html).toBe(
    '<div class="markdown-message"><p>Run <button aria-expanded="false" type="button" class="command-code" aria-label="! printf safe, run" data-status="idle">! printf safe<svg xmlns="http://www.w3.org/2000/svg" width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="lucide lucide-play" aria-hidden="true"><path d="M5 5a2 2 0 0 1 3.008-1.728l11.997 6.998a2 2 0 0 1 .003 3.458l-12 7A2 2 0 0 1 5 19z"></path></svg></button>.</p></div>',
  )
})

it.each([
  {
    name: 'the label of a link',
    message: (
      <MarkdownMessage sessionId="sample-session">
        {'[`! printf safe`](https://example.invalid/guide)'}
      </MarkdownMessage>
    ),
  },
  {
    name: 'a title',
    message: (
      <MarkdownMessage asTitle="link" sessionId="sample-session">
        {'Run `! printf safe`'}
      </MarkdownMessage>
    ),
  },
])('offers no inline command in $name', ({ message }) => {
  expect(renderToStaticMarkup(message).split('command-code').length - 1).toBe(0)
})

it('adds one Run button to a fenced block of bang commands', () => {
  const html = renderToStaticMarkup(
    <MarkdownMessage sessionId="sample-session">
      {'```sh\n! printf first\n! printf second\n```'}
    </MarkdownMessage>,
  )

  expect(html).toBe(
    [
      '<div class="markdown-message"><div class="syntax-code-block-container"><div class="syntax-code-block-toolbar"><span class="syntax-code-block-language">sh</span><div class="syntax-code-block-actions"><button type="button" class="code-block-run-button"><svg xmlns="http://www.w3.org/2000/svg" width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="lucide lucide-play" aria-hidden="true"><path d="M5 5a2 2 0 0 1 3.008-1.728l11.997 6.998a2 2 0 0 1 .003 3.458l-12 7A2 2 0 0 1 5 19z"></path></svg><strong>Run</strong></button><button class="syntax-code-block-copy-button" type="button" aria-label="Copy code" title="Copy code"><svg xmlns="http://www.w3.org/2000/svg" width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="lucide lucide-copy" aria-hidden="true"><rect width="14" height="14" x="8" y="8" rx="2" ry="2"></rect><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"></path></svg>Copy</button></div></div><pre class="syntax-code-block" data-language="sh"><code class="language-sh">! printf first',
      '! printf second',
      '</code></pre></div></div>',
    ].join(String.fromCharCode(10)),
  )
})

it('adds a Run button to an indented bang command block', () => {
  const html = renderToStaticMarkup(
    <MarkdownMessage sessionId="sample-session">
      {'    ! printf safe'}
    </MarkdownMessage>,
  )

  expect(html).toBe(
    '<div class="markdown-message"><div class="syntax-code-block-container"><div class="syntax-code-block-toolbar"><span class="syntax-code-block-language">text</span><div class="syntax-code-block-actions"><button type="button" class="code-block-run-button"><svg xmlns="http://www.w3.org/2000/svg" width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="lucide lucide-play" aria-hidden="true"><path d="M5 5a2 2 0 0 1 3.008-1.728l11.997 6.998a2 2 0 0 1 .003 3.458l-12 7A2 2 0 0 1 5 19z"></path></svg><strong>Run</strong></button><button class="syntax-code-block-copy-button" type="button" aria-label="Copy code" title="Copy code"><svg xmlns="http://www.w3.org/2000/svg" width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="lucide lucide-copy" aria-hidden="true"><rect width="14" height="14" x="8" y="8" rx="2" ry="2"></rect><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"></path></svg>Copy</button></div></div><pre class="syntax-code-block" data-language="text"><code class="language-text">! printf safe\n</code></pre></div></div>',
  )
})

it.each([
  {
    name: 'one block',
    lines: { start: 3, end: 3 },
    body: [
      '<div class="file-view-target" data-file-target=""><p>The limit is three attempts.</p></div>',
      '<ul>',
      '<li>2 seconds</li>',
      '</ul>',
    ],
  },
  {
    name: 'the blocks of a range',
    lines: { start: 3, end: 5 },
    body: [
      '<div class="file-view-target" data-file-target=""><p>The limit is three attempts.</p>',
      '<ul>',
      '<li>2 seconds</li>',
      '</ul></div>',
    ],
  },
  {
    name: 'no block past the end',
    lines: { start: 40, end: 40 },
    body: [
      '<p>The limit is three attempts.</p>',
      '<ul>',
      '<li>2 seconds</li>',
      '</ul>',
    ],
  },
])('marks $name holding the highlighted lines', ({ lines, body }) => {
  const html = renderToStaticMarkup(
    <MarkdownMessage highlightedLines={lines}>
      {'# Waits\n\nThe limit is three attempts.\n\n- 2 seconds'}
    </MarkdownMessage>,
  )

  expect(html).toBe(
    ['<div class="markdown-message"><h1>Waits</h1>', ...body].join('\n') +
      '</div>',
  )
})

function renderTitle(title: string) {
  return renderToStaticMarkup(
    <MarkdownCommandContextProvider
      sessionId="fixture-session"
      sessionTitle="Sample session"
    >
      <MarkdownMessage asTitle="link">{title}</MarkdownMessage>
    </MarkdownCommandContextProvider>,
  )
}

it.each([
  { name: 'an ordered list', title: '1. foo', body: '1. foo' },
  { name: 'a heading', title: '# foo', body: '# foo' },
  { name: 'a bullet list', title: '- foo', body: '- foo' },
  { name: 'a quote', title: '> foo', body: '&gt; foo' },
  { name: 'a rule', title: '---', body: '---' },
  { name: 'a code fence', title: '```foo', body: '```foo' },
  { name: 'an indented line', title: '    foo', body: 'foo' },
  { name: 'a definition', title: '[x]: y', body: '[x]: y' },
  {
    name: 'an image, which is not shown',
    title: '![foo](https://example.test/a.png)',
    body: '!<a href="https://example.test/a.png" target="_blank" rel="noopener noreferrer">foo</a>',
  },
  {
    name: 'a command, which cannot be run',
    title: '`! ls`',
    body: '<code>! ls</code>',
  },
])('keeps a title that looks like $name in one line', ({ title, body }) => {
  expect(renderTitle(title)).toBe(
    `<span class="markdown-message markdown-title"><span>${body}</span></span>`,
  )
})
