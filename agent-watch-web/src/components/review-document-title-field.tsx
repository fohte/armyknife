import '#components/review-document-title-field.css'

type ReviewDocumentTitleFieldProps = {
  label: string
  ariaLabel: string
  value: string
  disabled: boolean
  onChange: (value: string) => void
}

export function ReviewDocumentTitleField({
  label,
  ariaLabel,
  value,
  disabled,
  onChange,
}: ReviewDocumentTitleFieldProps) {
  return (
    <label className="review-document-title-field">
      <span>{label}</span>
      <textarea
        aria-label={ariaLabel}
        disabled={disabled}
        rows={1}
        value={value}
        onChange={(event) => {
          onChange(event.currentTarget.value.replace(/\r\n?|\n/g, ' '))
        }}
        onKeyDown={(event) => {
          if (event.key === 'Enter' && !event.nativeEvent.isComposing) {
            event.preventDefault()
          }
        }}
      />
    </label>
  )
}
