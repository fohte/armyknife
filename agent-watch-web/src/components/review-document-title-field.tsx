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
          const textarea = event.currentTarget
          const normalizedValue = textarea.value.replace(/\r\n?|\n/g, ' ')

          if (normalizedValue !== textarea.value) {
            const { selectionDirection, selectionEnd, selectionStart } =
              textarea
            textarea.value = normalizedValue
            textarea.setSelectionRange(
              selectionStart,
              selectionEnd,
              selectionDirection,
            )
          }

          onChange(normalizedValue)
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
