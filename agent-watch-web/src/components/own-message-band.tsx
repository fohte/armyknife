import '#components/own-message-band.css'

type OwnMessageBandProps = {
  time: string | null
  text: string
  onSelect: () => void
  onWheel: (event: WheelEvent) => void
}

export function OwnMessageBand({
  time,
  text,
  onSelect,
  onWheel,
}: OwnMessageBandProps) {
  return (
    <div
      className="own-message-band"
      // The band is outside the scroll container, which the wheel would miss.
      onWheel={(event) => {
        onWheel(event.nativeEvent)
      }}
    >
      <button
        type="button"
        aria-label={`Go to this message: ${text}`}
        onClick={onSelect}
      >
        <span className="own-message-band-from">
          {time === null ? 'You' : `You · ${time}`}
        </span>
        <span className="own-message-band-text">{text}</span>
      </button>
    </div>
  )
}
