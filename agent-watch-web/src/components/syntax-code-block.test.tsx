import { renderToStaticMarkup } from 'react-dom/server'
import { expect, it } from 'vitest'

import { SyntaxCodeBlock } from '#components/syntax-code-block'

it('renders code before the highlighter loads', () => {
  expect(
    renderToStaticMarkup(
      <SyntaxCodeBlock code={'echo "hello"'} language="bash" />,
    ),
  ).toBe(
    '<pre class="syntax-code-block" data-language="bash"><code class="language-bash">echo &quot;hello&quot;</code></pre>',
  )
})

it('keeps line wrappers and whitespace when highlighting is unavailable', () => {
  expect(
    renderToStaticMarkup(
      <SyntaxCodeBlock
        code={'first line\n\nthird line\n'}
        language="bash"
        lineClassName="command-line"
        highlightingEnabled={false}
      />,
    ),
  ).toBe(
    '<pre class="syntax-code-block" data-language="bash"><code class="language-bash"><span class="command-line">first line</span>\n<span class="command-line"></span>\n<span class="command-line">third line</span>\n<span class="command-line"></span></code></pre>',
  )
})

it('leaves unsupported languages without syntax tokens', async () => {
  const { highlightCode } = await import('./syntax-highlighter')

  expect(await highlightCode('opaque preview', 'unknown-format')).toBeNull()
})
