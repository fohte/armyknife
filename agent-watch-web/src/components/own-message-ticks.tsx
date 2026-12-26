import '#components/own-message-ticks.css'

import {
  type MouseEvent,
  type PointerEvent,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
} from 'react'

import type { OwnMessageEntry } from '#components/own-message-list'
import { partitionPoint } from '#components/partition-point'

// How many messages the tooltip shows on each side of the pointed one.
const NEIGHBORS = 2

type OwnMessageTicksProps = {
  // How many messages the whole conversation has.
  count: number
  // Your messages in order: `latest` follows `prefix`.
  prefix: readonly OwnMessageEntry[]
  latest: readonly OwnMessageEntry[]
  // The positions on the screen.
  view: { from: number; to: number }
  // Where the pointer is, as a fraction of the height of the ticks.
  pointed: number | null
  onPoint: (pointed: number | null) => void
  onSelect: (entry: OwnMessageEntry) => void
  onWheel: (event: WheelEvent) => void
  // The ticks of the phone, which a finger is dragged along.
  isMobile?: boolean
  // Whether the ticks of the phone show.
  shown?: boolean
  // A finger came down on the ticks of the phone, or left them.
  onHold?: (held: boolean) => void
}

function tickPath(entries: readonly OwnMessageEntry[]) {
  return entries.map(({ index }) => `M0 ${String(index)}h10`).join('')
}

// The number of the entry nearest to `position`, in a list in order.
function nearest(
  length: number,
  at: (i: number) => OwnMessageEntry | undefined,
  position: number,
) {
  const low = partitionPoint(
    length,
    (i) => (at(i)?.index ?? position) < position,
  )
  const before = at(low - 1)
  const after = at(low)
  return before !== undefined &&
    (after === undefined || position - before.index <= after.index - position)
    ? low - 1
    : low
}

function formatDate(timestamp: string | undefined) {
  const date = new Date(timestamp ?? '')
  if (Number.isNaN(date.getTime())) return null
  const pad = (value: number) => String(value).padStart(2, '0')
  return `${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}`
}

// Where your messages are in the whole conversation. For the pointer only:
// ⌥↑ and ⌥↓, or the band on a phone, make the same moves without it.
export function OwnMessageTicks({
  count,
  prefix,
  latest,
  view,
  pointed,
  onPoint,
  onSelect,
  onWheel,
  isMobile = false,
  shown = false,
  onHold,
}: OwnMessageTicksProps) {
  const railRef = useRef<HTMLDivElement>(null)
  const tooltipRef = useRef<HTMLDivElement>(null)
  // The finger being dragged along the ticks of the phone.
  const fingerRef = useRef<number | null>(null)
  const prefixPath = useMemo(() => tickPath(prefix), [prefix])
  const latestPath = useMemo(() => tickPath(latest), [latest])

  // A finger is never heard to lift from ticks that go away, or that change to
  // those of the other layout.
  useEffect(
    () => () => {
      fingerRef.current = null
      onHold?.(false)
      onPoint(null)
    },
    [isMobile, onHold, onPoint],
  )

  const length = prefix.length + latest.length
  const at = (i: number) =>
    i < prefix.length ? prefix[i] : latest[i - prefix.length]
  const target =
    pointed === null || length === 0
      ? null
      : nearest(length, at, pointed * count)
  const bright = target === null ? undefined : at(target)
  const rows =
    target === null
      ? []
      : Array.from({ length: NEIGHBORS * 2 + 1 }, (_, i) =>
          at(target - NEIGHBORS + i),
        ).filter((entry) => entry !== undefined)

  // Levels the bright row with its tick, as far as the conversation allows.
  useLayoutEffect(() => {
    const rail = railRef.current
    const tooltip = tooltipRef.current
    const row = tooltip?.querySelector<HTMLElement>('[data-bright]')
    const area = tooltip?.offsetParent
    if (bright === undefined || rail === null || tooltip === null) return
    if (!row || !area) return
    const tick = rail.offsetTop + (bright.index / count) * rail.clientHeight + 1
    const top = tick - tooltip.clientTop - row.offsetTop - row.offsetHeight / 2
    tooltip.style.top = `${String(
      Math.max(0, Math.min(top, area.clientHeight - tooltip.offsetHeight)),
    )}px`
  })

  const from = (view.from / count) * 100
  const size = ((view.to - view.from) / count) * 100
  const fractionAt = (event: MouseEvent<HTMLDivElement>) => {
    const box = event.currentTarget.getBoundingClientRect()
    return (event.clientY - box.top) / box.height
  }
  const lift = (event: PointerEvent, select: boolean) => {
    if (fingerRef.current !== event.pointerId) return
    fingerRef.current = null
    // The conversation has to scroll again before it is moved.
    onHold?.(false)
    if (select && bright !== undefined) onSelect(bright)
    onPoint(null)
  }
  // A phone picks by the finger lifting, so the click that follows does nothing.
  const pointerHandlers = isMobile
    ? {
        onPointerDown: (event: PointerEvent<HTMLDivElement>) => {
          if (fingerRef.current !== null) return
          fingerRef.current = event.pointerId
          event.currentTarget.setPointerCapture(event.pointerId)
          onHold?.(true)
          onPoint(fractionAt(event))
        },
        onPointerMove: (event: PointerEvent<HTMLDivElement>) => {
          if (fingerRef.current === event.pointerId) onPoint(fractionAt(event))
        },
        onPointerUp: (event: PointerEvent) => {
          lift(event, true)
        },
        onPointerCancel: (event: PointerEvent) => {
          lift(event, false)
        },
      }
    : {
        onPointerMove: (event: PointerEvent<HTMLDivElement>) => {
          onPoint(fractionAt(event))
        },
        onPointerLeave: () => {
          onPoint(null)
        },
        onClick: (event: MouseEvent<HTMLDivElement>) => {
          // A tap leaves nothing pointed, so it picks from where it landed.
          const entry =
            bright ?? at(nearest(length, at, fractionAt(event) * count))
          if (entry !== undefined) onSelect(entry)
        },
      }
  return (
    <>
      <div
        ref={railRef}
        className="own-message-ticks"
        data-mobile={isMobile ? 'true' : undefined}
        data-shown={isMobile && shown ? 'true' : undefined}
        aria-hidden="true"
        {...pointerHandlers}
        // Keeps the focus and the selection where they are.
        onMouseDown={(event) => {
          event.preventDefault()
        }}
        onWheel={(event) => {
          onWheel(event.nativeEvent)
        }}
      >
        <span
          className="own-message-ticks-view"
          style={{
            top: `min(${String(from)}%, 100% - max(8px, ${String(size)}%))`,
            height: `max(8px, ${String(size)}%)`,
          }}
        />
        <svg viewBox={`0 0 10 ${String(count)}`} preserveAspectRatio="none">
          <path d={prefixPath} />
          <path d={latestPath} />
        </svg>
        {bright === undefined ? null : (
          <span
            className="own-message-ticks-bright"
            style={{ top: `${String((bright.index / count) * 100)}%` }}
          />
        )}
      </div>
      {bright === undefined ? null : (
        <div
          ref={tooltipRef}
          className="own-message-ticks-tooltip"
          data-mobile={isMobile ? 'true' : undefined}
          role="tooltip"
          aria-hidden="true"
        >
          {rows.map((entry) => {
            const date = formatDate(entry.timestamp)
            return (
              <div
                key={entry.index}
                className="own-message-ticks-row"
                data-bright={entry === bright ? 'true' : undefined}
              >
                {date === null ? null : <time>{date}</time>}
                <span>{entry.text}</span>
              </div>
            )
          })}
        </div>
      )}
    </>
  )
}
