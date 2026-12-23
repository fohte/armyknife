import '#components/reference-link.css'

import { Tooltip } from '@base-ui/react/tooltip'
import {
  createContext,
  type MouseEvent,
  type ReactNode,
  useContext,
  useRef,
  useState,
} from 'react'

import { isModifiedClick } from '#components/is-modified-click'
import { MobileSheet } from '#components/mobile-sheet'
import {
  ReferenceCard,
  type ReferenceCardContent,
} from '#components/reference-card'
import { ReferenceCardCloseContext } from '#components/reference-card-close-context'
import { ReferenceIcon, type ReferenceState } from '#components/reference-icon'

type ReferenceLinkText =
  // The reference as the author wrote it, with no state icon or title.
  | {
      children: ReactNode
      state?: undefined
      identifier?: undefined
      title?: undefined
    }
  | {
      children?: undefined
      state: ReferenceState
      identifier?: string | undefined
      title?: string | undefined
    }

export type ReferenceLinkProps = ReferenceLinkText & {
  href: string
  newTab?: boolean | undefined
  // Replaces navigation on a plain click.
  onOpen?: (() => void) | undefined
  // What opens stays in the page, so a modified click means the same as a
  // plain one.
  opensInPlace?: boolean | undefined
  // Whether what the link opens in place is shown.
  expanded?: boolean | undefined
  card: ReferenceCardContent
  // Called when the card is brought up, by hover or by opening the sheet.
  onShowCard?: (() => void) | undefined
  // Phones have no hover, so a tap shows the card in a bottom sheet.
  sheet?: boolean | undefined
  open?: boolean | undefined
  anchorTitle?: string | undefined
}

// Set where a reference is shown but cannot be pressed, such as inside a button.
export const StillReferences = createContext(false)

export function ReferenceLink(props: ReferenceLinkProps) {
  const still = useContext(StillReferences)
  const { href, newTab = false, onOpen, card, sheet = false, open } = props
  const { opensInPlace = false, expanded } = props
  const [internalOpen, setInternalOpen] = useState(false)
  const isOpen = open ?? internalOpen
  const anchorRef = useRef<HTMLAnchorElement>(null)
  // The card of a link in a modal dialog goes into the dialog, which covers
  // the rest of the page.
  const [dialog, setDialog] = useState<HTMLDialogElement>()
  const setOpen = (next: boolean) => {
    setInternalOpen(next)
    if (!next) return
    setDialog(anchorRef.current?.closest('dialog') ?? undefined)
    props.onShowCard?.()
  }
  const close = () => {
    setOpen(false)
  }
  const target = newTab
    ? { rel: 'noopener noreferrer', target: '_blank' }
    : undefined

  // A click that the browser is left to follow, such as to open a new tab.
  const followsHref = (event: MouseEvent<HTMLAnchorElement>) =>
    !opensInPlace && isModifiedClick(event)

  const openOnClick = (event: MouseEvent<HTMLAnchorElement>) => {
    if (onOpen === undefined || followsHref(event)) return
    event.preventDefault()
    onOpen()
  }

  const content =
    props.state === undefined ? (
      props.children
    ) : (
      <>
        <ReferenceIcon
          className="reference-link-icon"
          path={props.state.icon}
          color={props.state.color}
          label={props.state.label}
        />
        {props.identifier === undefined ? null : (
          <span className="reference-link-identifier">{props.identifier}</span>
        )}
        {props.title === undefined ? null : (
          <span className="reference-link-title">{props.title}</span>
        )}
      </>
    )

  if (still) return <span className="reference-link">{content}</span>

  const link = (
    <a
      ref={anchorRef}
      className="reference-link"
      href={href}
      title={props.anchorTitle}
      aria-expanded={expanded}
      {...target}
      onClick={(event) => {
        if (event.button !== 0) return
        event.stopPropagation()
        if (sheet && !followsHref(event)) {
          event.preventDefault()
          setOpen(true)
          return
        }
        openOnClick(event)
      }}
    >
      {content}
    </a>
  )

  if (sheet) {
    return (
      <>
        {link}
        {isOpen ? (
          <MobileSheet
            label="Reference"
            className="reference-sheet"
            onClose={close}
            focusContainer
            portal={dialog ?? true}
            stopPropagation
          >
            <ReferenceCardCloseContext value={close}>
              <ReferenceCard
                content={card}
                action={{
                  href,
                  ...target,
                  onClick: (event) => {
                    close()
                    openOnClick(event)
                  },
                }}
              />
            </ReferenceCardCloseContext>
          </MobileSheet>
        ) : null}
      </>
    )
  }

  return (
    <Tooltip.Root open={isOpen} onOpenChange={setOpen}>
      {/* Without a close delay, the card closes on a pointer that pauses in the
          gap on its way to the card. */}
      <Tooltip.Trigger delay={200} closeDelay={300} render={link} />
      <Tooltip.Portal container={dialog}>
        <Tooltip.Positioner className="reference-popover" sideOffset={8}>
          <Tooltip.Popup>
            {isOpen ? (
              <ReferenceCardCloseContext value={close}>
                <ReferenceCard content={card} />
              </ReferenceCardCloseContext>
            ) : null}
          </Tooltip.Popup>
        </Tooltip.Positioner>
      </Tooltip.Portal>
    </Tooltip.Root>
  )
}
