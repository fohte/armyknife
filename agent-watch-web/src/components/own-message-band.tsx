import '#components/own-message-band.css'

import { ArrowDown, ArrowUp, type LucideIcon } from 'lucide-react'
import { useLayoutEffect, useRef } from 'react'

type OwnMessageBandProps = {
  time: string | null
  text: string
  previousDisabled: boolean
  nextDisabled: boolean
  onSelect: () => void
  onPrevious: () => void
  onNext: () => void
  onWheel: (event: WheelEvent) => void
  // The band goes away with the focus in it.
  onFocusLost: () => void
}

function StepButton({
  label,
  icon: Icon,
  disabled,
  onClick,
}: {
  label: string
  icon: LucideIcon
  disabled: boolean
  onClick: () => void
}) {
  return (
    <button
      type="button"
      className="own-message-band-step"
      aria-label={label}
      title={label}
      // A disabled button would drop the focus.
      aria-disabled={disabled}
      onClick={() => {
        if (!disabled) onClick()
      }}
    >
      <Icon aria-hidden="true" size={16} />
    </button>
  )
}

export function OwnMessageBand({
  time,
  text,
  previousDisabled,
  nextDisabled,
  onSelect,
  onPrevious,
  onNext,
  onWheel,
  onFocusLost,
}: OwnMessageBandProps) {
  const bandRef = useRef<HTMLDivElement>(null)
  const onFocusLostRef = useRef(onFocusLost)
  onFocusLostRef.current = onFocusLost

  // Runs while the band is still in the document.
  useLayoutEffect(() => {
    const band = bandRef.current
    return () => {
      if (band?.contains(document.activeElement) === true) {
        onFocusLostRef.current()
      }
    }
  }, [])

  return (
    <div
      ref={bandRef}
      className="own-message-band"
      // The band is outside the scroll container, which the wheel would miss.
      onWheel={(event) => {
        onWheel(event.nativeEvent)
      }}
    >
      <button
        type="button"
        className="own-message-band-go"
        aria-label={`Go to this message: ${text}`}
        onClick={onSelect}
      >
        <span className="own-message-band-from">
          {time === null ? 'You' : `You · ${time}`}
        </span>
        <span className="own-message-band-text">{text}</span>
      </button>
      <StepButton
        label="Previous message of mine"
        icon={ArrowUp}
        disabled={previousDisabled}
        onClick={onPrevious}
      />
      <StepButton
        label="Next message of mine"
        icon={ArrowDown}
        disabled={nextDisabled}
        onClick={onNext}
      />
    </div>
  )
}
