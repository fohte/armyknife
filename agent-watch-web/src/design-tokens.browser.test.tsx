import '#index.css'
import '#components/async-action-item.css'
import '#components/command-frame.css'
import '#components/conversation-status-band.css'
import '#components/inbox-filter.css'
import '#components/inbox-filter-mobile.css'
import '#components/inbox-filter-saved-views.css'
import '#components/inbox-item-row.css'
import '#components/nav-session-list.css'
import '#components/review-draft-switcher.css'
import '#components/session-info.css'
import '#components/session-task-links.css'
import '#components/syntax-code-block.css'
import '#components/wait-palette.css'
import '#components/wait-palette-mobile.css'

import { Button } from '@fohte/ui/button'
import { act, createRef, type ReactNode } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, onTestFinished, vi } from 'vitest'
import { page, userEvent } from 'vitest/browser'

import { CommandCode } from '#components/command-code'

let container: HTMLDivElement
let root: Root | null = null

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true)
  container = document.createElement('div')
  container.className = 'agent-watch-shell'
  document.body.append(container)
})

afterEach(() => {
  if (root !== null) act(() => root?.unmount())
  root = null
  container.remove()
  vi.unstubAllGlobals()
})

it('keeps plain button hover neutral while destructive hover stays red', async () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <>
        <Button aria-label="neutral action" variant="plain">
          More
        </Button>
        <Button aria-label="destructive action" variant="destructive">
          Reject
        </Button>
      </>,
    )
  })

  const plainButton = container.querySelector<HTMLButtonElement>(
    '[aria-label="neutral action"]',
  )
  const destructiveButton = container.querySelector<HTMLButtonElement>(
    '[aria-label="destructive action"]',
  )
  if (plainButton === null || destructiveButton === null) {
    throw new Error('Expected both buttons to render')
  }

  await userEvent.hover(plainButton)
  const plainHoverColor = getComputedStyle(plainButton).color
  await userEvent.hover(destructiveButton)
  await new Promise((resolve) => setTimeout(resolve, 250))

  const getHoverColors = () => ({
    plainHoverColor,
    destructiveHoverColor: getComputedStyle(destructiveButton).color,
  })
  expect(getHoverColors()).toEqual({
    plainHoverColor: 'rgb(212, 212, 216)',
    destructiveHoverColor: 'rgb(248, 113, 113)',
  })
})

it('marks a command that ran in the success theme color', () => {
  root = createRoot(container)
  act(() => {
    root?.render(
      <CommandCode code="echo sample" state={{ status: 'succeeded' }} />,
    )
  })

  const icon = container.querySelector('svg')
  if (icon === null) throw new Error('Expected the command icon to render')

  expect(getComputedStyle(icon).color).toBe('rgb(74, 222, 128)')
})

async function readOutline(element: HTMLElement) {
  // Non-plain buttons use `transition-all`, so wait for the final values.
  await Promise.all(
    element.getAnimations().map((animation) => animation.finished),
  )
  const style = getComputedStyle(element)
  return style.outlineStyle === 'none'
    ? 'none'
    : `${style.outlineStyle} ${style.outlineWidth} ${style.outlineColor} offset ${style.outlineOffset}`
}

function renderButtons(children: ReactNode) {
  root = createRoot(container)
  act(() => {
    root?.render(children)
  })
  return [...container.querySelectorAll('button')]
}

const ring = 'solid 2px rgb(161, 161, 170) offset 2px'

async function readOutlineAroundTab(element: HTMLElement) {
  const before = await readOutline(element)
  await act(async () => userEvent.tab())
  return {
    before,
    focused: document.activeElement === element,
    outline: await readOutline(element),
  }
}

it.each([
  {
    name: 'plain button',
    content: <Button variant="plain">More</Button>,
    shellClass: 'agent-watch-shell',
    expected: ring,
  },
  {
    name: 'bordered button',
    content: <Button>More</Button>,
    shellClass: 'agent-watch-shell',
    expected: ring,
  },
  {
    name: 'button element in the shell',
    content: <button type="button">More</button>,
    shellClass: 'agent-watch-shell',
    expected: ring,
  },
  {
    name: 'button element outside the shell',
    content: <button type="button">More</button>,
    shellClass: '',
    expected: ring,
  },
  {
    name: '`@fohte/ui` button outside the shell',
    content: <Button>More</Button>,
    shellClass: '',
    expected: 'none',
  },
])(
  'gives a $name the expected outline only while the keyboard focuses it',
  async ({ content, shellClass, expected }) => {
    container.className = shellClass
    const [button] = renderButtons(content)
    if (button === undefined) throw new Error('Expected the button to render')

    expect(await readOutlineAroundTab(button)).toEqual({
      before: 'none',
      focused: true,
      outline: expected,
    })
  },
)

it('outlines the Cancel button of the Wait palette on a phone', async () => {
  const { innerWidth, innerHeight } = window
  onTestFinished(() => page.viewport(innerWidth, innerHeight))
  await page.viewport(390, 844)
  const [button] = renderButtons(
    <div className="wait-palette-overlay" data-mobile="true">
      <button type="button" className="wait-palette-cancel">
        Cancel
      </button>
    </div>,
  )
  if (button === undefined) throw new Error('Expected the button to render')

  expect(await readOutlineAroundTab(button)).toEqual({
    before: 'none',
    focused: true,
    outline: ring,
  })
})

const transparent = 'rgba(0, 0, 0, 0)'
const active = 'rgb(63, 63, 70)'

const selectedSessionRow = (
  <Button variant="plain" className="session-row is-selected">
    Sample session
  </Button>
)

const focusBright = 'rgb(82, 82, 91)'
const codeResting = 'rgb(139, 139, 148)'
const codeFocused = 'rgb(212, 212, 216)'

const filterField = (className: string) => (
  <Button variant="plain" className={`inbox-filter-field${className}`}>
    <span>Project</span>
    <code>project:</code>
  </Button>
)

const highlightedViewRow = (
  <div className="inbox-filter-dialog">
    <ul className="inbox-filter-views">
      <li className="inbox-filter-view is-highlighted">
        <Button variant="plain" className="inbox-filter-view-select">
          Sample view
        </Button>
        <Button variant="plain" className="inbox-filter-view-delete">
          ×
        </Button>
      </li>
    </ul>
  </div>
)

const white = 'rgb(250, 250, 250)'
const whiteButton = {
  resting: white,
  restingText: 'rgb(10, 10, 10)',
  litText: white,
}

const phoneInboxRow = (children: ReactNode) => (
  <ul>
    <li className="session-list-item">
      <div className="inbox-row-swipe-actions" />
      {children}
    </li>
  </ul>
)

const phoneCloseControls = phoneInboxRow(
  <div className="async-action-controls">
    <button type="button">Close and keep worktree</button>
    <button type="button" className="async-action-discard">
      Discard changes…
    </button>
  </div>,
)

interface EdgeButton {
  name: string
  layout: string
  content: ReactNode
  litSelector: string
  resting: string
  litBackground?: string
  restingCode?: string
  litCode?: string
  restingText?: string
  litText?: string
}

const edgeButtons: EdgeButton[] = [
  {
    name: 'selected filter field',
    layout: 'desktop',
    content: (
      <div className="inbox-filter-dialog">{filterField(' is-selected')}</div>
    ),
    litSelector: 'button',
    resting: active,
    litBackground: focusBright,
    restingCode: codeResting,
    litCode: codeFocused,
  },
  {
    name: 'unselected filter field',
    layout: 'desktop',
    content: <div className="inbox-filter-dialog">{filterField('')}</div>,
    litSelector: 'button',
    resting: transparent,
    litBackground: focusBright,
    restingCode: codeResting,
    litCode: codeFocused,
  },
  {
    name: 'highlighted saved view row',
    layout: 'desktop',
    content: highlightedViewRow,
    litSelector: '.inbox-filter-view',
    resting: active,
    litBackground: focusBright,
  },
  {
    name: 'filter field on a phone',
    layout: 'mobile',
    content: (
      <div className="inbox-filter-mobile-dialog">{filterField('')}</div>
    ),
    litSelector: 'button',
    resting: transparent,
    restingCode: codeResting,
    litCode: codeResting,
  },
  {
    name: 'selected session row',
    layout: 'desktop',
    content: selectedSessionRow,
    litSelector: 'button',
    resting: 'rgb(38, 38, 38)',
  },
  {
    name: 'selected session row on a phone',
    layout: 'mobile',
    content: selectedSessionRow,
    litSelector: 'button',
    resting: transparent,
  },
  {
    name: 'plain element navigation row',
    layout: 'desktop',
    content: (
      <button type="button" className="nav-row-button">
        Sample session
      </button>
    ),
    litSelector: 'button',
    resting: transparent,
  },
  {
    name: 'status band toggle',
    layout: 'desktop',
    content: (
      <div className="conversation-status-band-row">
        <Button variant="plain" className="conversation-status-band-toggle" />
        <span>Working</span>
      </div>
    ),
    litSelector: '.conversation-status-band-row',
    resting: transparent,
  },
  {
    name: 'session info row',
    layout: 'desktop',
    content: (
      <button type="button" className="session-info-row">
        Sample task
      </button>
    ),
    litSelector: 'button',
    resting: transparent,
  },
  {
    name: 'code block button',
    layout: 'desktop',
    content: (
      <div className="syntax-code-block-actions">
        <button type="button">Copy</button>
      </div>
    ),
    litSelector: 'button',
    resting: transparent,
  },
  {
    name: 'command frame button',
    layout: 'desktop',
    content: (
      <div className="command-frame">
        <button type="button">Run</button>
      </div>
    ),
    litSelector: 'button',
    resting: transparent,
  },
  {
    name: 'linked task count',
    layout: 'desktop',
    content: (
      <button type="button" className="session-task-links">
        +1
      </button>
    ),
    litSelector: 'button',
    resting: transparent,
  },
  {
    name: 'selected review draft option',
    layout: 'desktop',
    content: (
      <button
        type="button"
        className="review-draft-switcher-option"
        role="option"
        aria-selected="true"
      >
        Sample draft
      </button>
    ),
    litSelector: 'button',
    resting: 'rgb(42, 42, 46)',
  },
  {
    name: 'code block Cancel button',
    layout: 'desktop',
    content: (
      <div className="syntax-code-block-actions">
        <button type="button" className="code-block-cancel-button">
          Cancel
        </button>
      </div>
    ),
    litSelector: 'button',
    ...whiteButton,
  },
  {
    name: 'command frame Cancel button',
    layout: 'desktop',
    content: (
      <div className="command-frame">
        <button type="button" className="command-frame-cancel">
          Cancel
        </button>
      </div>
    ),
    litSelector: 'button',
    ...whiteButton,
  },
  {
    name: 'close confirmation below a phone Inbox row',
    layout: 'mobile',
    content: phoneCloseControls,
    litSelector: 'button',
    ...whiteButton,
  },
  {
    name: 'close failure Retry below a phone Inbox row',
    layout: 'mobile',
    content: phoneInboxRow(
      <div className="inbox-item-close-failure">
        <button type="button">Retry</button>
      </div>,
    ),
    litSelector: 'button',
    resting: transparent,
    restingText: white,
    litText: white,
  },
]

function renderEdgeButton({
  layout,
  content,
  litSelector,
  restingText,
}: EdgeButton) {
  container.dataset['layout'] = layout
  const [button] = renderButtons(content)
  const lit = container.querySelector<HTMLElement>(litSelector)
  if (button === undefined || lit === null) {
    throw new Error('Expected the button to render')
  }
  // Somewhere to rest the pointer, so that no hover style applies.
  const away = document.createElement('div')
  away.style.cssText =
    'position: fixed; right: 0; bottom: 0; width: 8px; height: 8px'
  container.append(away)

  return {
    button,
    moveAway: () => userEvent.hover(away),
    readStyle: async () => {
      const outline = await readOutline(button)
      await Promise.all(
        lit.getAnimations().map((animation) => animation.finished),
      )
      const code = lit.querySelector('code')
      return {
        outline,
        background: getComputedStyle(lit).backgroundColor,
        code: code === null ? undefined : getComputedStyle(code).color,
        text:
          restingText === undefined ? undefined : getComputedStyle(lit).color,
      }
    },
  }
}

it.each(edgeButtons)(
  'lights up a $name instead of outlining it while the keyboard focuses it',
  async (edgeButton) => {
    const { button, moveAway, readStyle } = renderEdgeButton(edgeButton)

    const readAroundTab = async () => {
      await moveAway()
      const before = await readStyle()
      await act(async () => userEvent.tab())
      const focused = await readStyle()
      await userEvent.hover(button)
      return { before, focused, hovered: await readStyle() }
    }

    const lit = {
      outline: 'none',
      background: edgeButton.litBackground ?? active,
      code: edgeButton.litCode,
      text: edgeButton.litText,
    }
    expect(await readAroundTab()).toEqual({
      before: {
        outline: 'none',
        background: edgeButton.resting,
        code: edgeButton.restingCode,
        text: edgeButton.restingText,
      },
      focused: lit,
      hovered: lit,
    })
  },
)

it.each(edgeButtons)(
  'leaves a $name as it is after a mouse click',
  async (edgeButton) => {
    const { button, moveAway, readStyle } = renderEdgeButton(edgeButton)

    const readAfterClick = async () => {
      await act(async () => userEvent.click(button))
      await moveAway()
      return {
        focused: document.activeElement === button,
        ...(await readStyle()),
      }
    }

    expect(await readAfterClick()).toEqual({
      focused: true,
      outline: 'none',
      background: edgeButton.resting,
      code: edgeButton.restingCode,
      text: edgeButton.restingText,
    })
  },
)

it('outlines the discard button below a phone Inbox row without lighting it up', async () => {
  container.dataset['layout'] = 'mobile'
  const [, discardButton] = renderButtons(phoneCloseControls)
  if (discardButton === undefined) {
    throw new Error('Expected the close confirmation to render')
  }

  const readAfterTabbingToDiscard = async () => {
    await act(async () => userEvent.tab())
    await act(async () => userEvent.tab())
    return {
      focused: document.activeElement === discardButton,
      outline: await readOutline(discardButton),
      background: getComputedStyle(discardButton).backgroundColor,
    }
  }

  expect(await readAfterTabbingToDiscard()).toEqual({
    focused: true,
    outline: ring,
    background: transparent,
  })
})

it('outlines the delete button of a saved view without lighting up its row', async () => {
  const [, deleteButton] = renderButtons(highlightedViewRow)
  const row = container.querySelector<HTMLElement>('.inbox-filter-view')
  if (deleteButton === undefined || row === null) {
    throw new Error('Expected the saved view row to render')
  }

  const readAfterTabbingToDelete = async () => {
    await act(async () => userEvent.tab())
    await act(async () => userEvent.tab())
    return {
      focused: document.activeElement === deleteButton,
      outline: await readOutline(deleteButton),
      rowBackground: getComputedStyle(row).backgroundColor,
    }
  }

  expect(await readAfterTabbingToDelete()).toEqual({
    focused: true,
    outline: ring,
    rowBackground: active,
  })
})

const yellow = 'rgb(251, 191, 36)'
const red = 'rgb(248, 113, 113)'

const savedViewCounts = [
  { name: 'gray', modifier: '', resting: codeResting, focused: codeFocused },
  {
    name: 'yellow',
    modifier: ' is-needs-action',
    resting: yellow,
    focused: yellow,
  },
  {
    name: 'red',
    modifier: ' is-error',
    resting: red,
    focused: 'rgb(252, 165, 165)',
  },
]

function renderSavedViewCount(modifier: string) {
  const [button] = renderButtons(
    <div className="inbox-filter-dialog">
      <Button variant="plain" className="inbox-filter-view-select">
        <span className={`inbox-filter-view-count${modifier}`}>3</span>
      </Button>
    </div>,
  )
  const count = container.querySelector<HTMLElement>('.inbox-filter-view-count')
  if (button === undefined || count === null) {
    throw new Error('Expected the saved view count to render')
  }
  return { button, readColor: () => getComputedStyle(count).color }
}

it.each(savedViewCounts)(
  'keeps a $name saved view count readable while the keyboard focuses it',
  async ({ modifier, resting, focused }) => {
    const { readColor } = renderSavedViewCount(modifier)

    const readAroundTab = async () => {
      const before = readColor()
      await act(async () => userEvent.tab())
      return { before, focused: readColor() }
    }

    expect(await readAroundTab()).toEqual({ before: resting, focused })
  },
)

it.each(savedViewCounts)(
  'leaves a $name saved view count as it is after a mouse click',
  async ({ modifier, resting }) => {
    const { button, readColor } = renderSavedViewCount(modifier)

    const readAfterClick = async () => {
      await act(async () => userEvent.click(button))
      return {
        focused: document.activeElement === button,
        color: readColor(),
      }
    }

    expect(await readAfterClick()).toEqual({ focused: true, color: resting })
  },
)

it('shows no outline after a mouse click, even when the click moves focus', async () => {
  const targetRef = createRef<HTMLButtonElement>()
  const [elementButton, clickedButton, movingButton, targetButton] =
    renderButtons(
      <>
        <button type="button">Element</button>
        <Button>Stay</Button>
        <Button onClick={() => targetRef.current?.focus()}>Move</Button>
        <Button ref={targetRef}>Target</Button>
      </>,
    )
  if (
    elementButton === undefined ||
    clickedButton === undefined ||
    movingButton === undefined ||
    targetButton === undefined
  ) {
    throw new Error('Expected all buttons to render')
  }

  const clickButtons = async () => {
    await act(async () => userEvent.click(elementButton))
    const element = {
      focused: document.activeElement === elementButton,
      outline: await readOutline(elementButton),
    }
    await act(async () => userEvent.click(clickedButton))
    const clicked = {
      focused: document.activeElement === clickedButton,
      outline: await readOutline(clickedButton),
    }
    await act(async () => userEvent.click(movingButton))
    const moved = {
      focused: document.activeElement === targetButton,
      outline: await readOutline(targetButton),
    }
    return { element, clicked, moved }
  }

  expect(await clickButtons()).toEqual({
    element: { focused: true, outline: 'none' },
    clicked: { focused: true, outline: 'none' },
    moved: { focused: true, outline: 'none' },
  })
})
