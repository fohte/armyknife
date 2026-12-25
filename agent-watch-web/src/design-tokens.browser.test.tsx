import '#index.css'
import '#components/conversation-status-band.css'
import '#components/nav-session-list.css'

import { Button } from '@fohte/ui/button'
import { act, createRef, type ReactNode } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { userEvent } from 'vitest/browser'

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

it.each([
  { name: 'plain', variant: 'plain', expected: ring },
  { name: 'bordered', variant: 'default', expected: ring },
] as const)(
  'outlines a $name button only while the keyboard focuses it',
  async ({ variant, expected }) => {
    const [button] = renderButtons(<Button variant={variant}>More</Button>)
    if (button === undefined) throw new Error('Expected the button to render')

    const readOutlineAroundTab = async () => {
      const before = await readOutline(button)
      await act(async () => userEvent.tab())
      return { before, focused: await readOutline(button) }
    }

    expect(await readOutlineAroundTab()).toEqual({
      before: 'none',
      focused: expected,
    })
  },
)

const transparent = 'rgba(0, 0, 0, 0)'
const active = 'rgb(63, 63, 70)'

const selectedSessionRow = (
  <Button variant="plain" className="session-row is-selected">
    Sample session
  </Button>
)

const edgeButtons = [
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
]

function renderEdgeButton({
  layout,
  content,
  litSelector,
}: (typeof edgeButtons)[number]) {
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
      return { outline, background: getComputedStyle(lit).backgroundColor }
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

    const lit = { outline: 'none', background: active }
    expect(await readAroundTab()).toEqual({
      before: { outline: 'none', background: edgeButton.resting },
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
    })
  },
)

it('shows no outline after a mouse click, even when the click moves focus', async () => {
  const targetRef = createRef<HTMLButtonElement>()
  const [clickedButton, movingButton, targetButton] = renderButtons(
    <>
      <Button>Stay</Button>
      <Button onClick={() => targetRef.current?.focus()}>Move</Button>
      <Button ref={targetRef}>Target</Button>
    </>,
  )
  if (
    clickedButton === undefined ||
    movingButton === undefined ||
    targetButton === undefined
  ) {
    throw new Error('Expected all buttons to render')
  }

  const clickBothButtons = async () => {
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
    return { clicked, moved }
  }

  expect(await clickBothButtons()).toEqual({
    clicked: { focused: true, outline: 'none' },
    moved: { focused: true, outline: 'none' },
  })
})
