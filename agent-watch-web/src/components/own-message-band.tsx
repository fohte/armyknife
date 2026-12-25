import '#components/own-message-band.css'

type OwnMessageBandProps = {
  time: string | null
  text: string
  onSelect: () => void
}

export function OwnMessageBand({ time, text, onSelect }: OwnMessageBandProps) {
  return (
    <div className="own-message-band">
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
