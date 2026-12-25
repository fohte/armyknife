import '#index.css'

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
  { name: 'plain', variant: 'plain', className: '', expected: ring },
  { name: 'bordered', variant: 'default', className: '', expected: ring },
  {
    name: 'session row',
    variant: 'plain',
    className: 'session-row',
    expected: 'solid 2px rgb(96, 165, 250) offset -2px',
  },
] as const)(
  'outlines a $name button only while the keyboard focuses it',
  async ({ variant, className, expected }) => {
    const [button] = renderButtons(
      <Button variant={variant} className={className}>
        More
      </Button>,
    )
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
