import { useEffect, useState } from 'react'

import {
  isJsonObject,
  type JsonPathPart,
} from '#components/review-document-panel/json'
import type { JsonValue } from '#types'

function NumberField({
  name,
  value,
  disabled,
  onChange,
}: {
  name: string
  value: number
  disabled: boolean
  onChange: (value: JsonValue) => void
}) {
  const [inputValue, setInputValue] = useState(String(value))

  useEffect(() => {
    setInputValue(String(value))
  }, [disabled, value])

  return (
    <input
      aria-label={name}
      className="review-document-input review-document-number-input"
      disabled={disabled}
      inputMode="decimal"
      type="text"
      value={inputValue}
      onBlur={() => {
        if (inputValue === '' || !Number.isFinite(Number(inputValue))) {
          setInputValue(String(value))
        }
      }}
      onChange={(event) => {
        const nextValue = event.currentTarget.value
        setInputValue(nextValue)
        if (nextValue !== '' && Number.isFinite(Number(nextValue))) {
          onChange(Number(nextValue))
        }
      }}
    />
  )
}

export function ReviewDocumentPanelFieldEditor({
  name,
  value,
  path,
  disabled,
  onChange,
}: {
  name: string
  value: JsonValue
  path: readonly JsonPathPart[]
  disabled: boolean
  onChange: (path: readonly JsonPathPart[], value: JsonValue) => void
}) {
  if (isJsonObject(value)) {
    return (
      <div className="review-document-field-group">
        <h3 className="review-document-group-title">{name}</h3>
        <dl className="review-document-fields review-document-fields--nested">
          {Object.entries(value).map(([key, nestedValue]) => (
            <ReviewDocumentPanelFieldEditor
              key={key}
              name={key}
              path={[...path, key]}
              disabled={disabled}
              value={nestedValue}
              onChange={onChange}
            />
          ))}
        </dl>
      </div>
    )
  }

  if (Array.isArray(value)) {
    return (
      <div className="review-document-field-group">
        <dt className="review-document-group-title">{name}</dt>
        <dd className="review-document-group-content">
          <ol className="review-document-array">
            {value.map((item, index) => (
              <li key={index}>
                <dl className="review-document-fields">
                  <ReviewDocumentPanelFieldEditor
                    name={`Item ${String(index + 1)}`}
                    path={[...path, index]}
                    disabled={disabled}
                    value={item}
                    onChange={onChange}
                  />
                </dl>
              </li>
            ))}
          </ol>
        </dd>
      </div>
    )
  }

  if (typeof value === 'boolean') {
    return (
      <div className="review-document-field">
        <dt className="review-document-field-key">{name}</dt>
        <dd className="review-document-field-value">
          <input
            aria-label={name}
            checked={value}
            className="review-document-checkbox"
            disabled={disabled}
            type="checkbox"
            onChange={(event) => {
              onChange(path, event.currentTarget.checked)
            }}
          />
        </dd>
      </div>
    )
  }

  const inputValue = value === null ? '' : String(value)
  return (
    <div className="review-document-field">
      <dt className="review-document-field-key">{name}</dt>
      <dd className="review-document-field-value">
        {typeof value === 'number' ? (
          <NumberField
            name={name}
            value={value}
            disabled={disabled}
            onChange={(nextValue) => {
              onChange(path, nextValue)
            }}
          />
        ) : (
          <input
            aria-label={name}
            className="review-document-input"
            disabled={disabled}
            type="text"
            value={inputValue}
            onChange={(event) => {
              onChange(path, event.currentTarget.value)
            }}
          />
        )}
      </dd>
    </div>
  )
}
