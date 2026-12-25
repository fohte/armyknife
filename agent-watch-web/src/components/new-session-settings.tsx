import '#components/new-session-settings.css'

import { Popover, PopoverContent, PopoverTrigger } from '@fohte/ui/popover'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
} from '@fohte/ui/select'
import { ChevronDown } from 'lucide-react'
import { type ReactNode, type RefCallback, useCallback, useRef } from 'react'
import { flushSync } from 'react-dom'

import type { SessionEngine } from '#new-session-api'
import type { NewSessionState } from '#use-new-session'

export type NewSessionSetting = 'engine' | 'model' | 'effort'

type NewSessionSettingsProps = {
  state: NewSessionState
  isMobile: boolean
  disabled: boolean
  openSetting: NewSessionSetting | null
  focusedSetting?: NewSessionSetting | undefined
  onOpenSettingChange: (setting: NewSessionSetting | null) => void
}

type SettingOption = { value: string; label: string }

type SettingFieldProps = {
  label: string
  prefix?: string
  value: string
  options: readonly SettingOption[]
  isMobile: boolean
  disabled: boolean
  open: boolean
  autoFocus: boolean
  triggerRef?: RefCallback<HTMLElement>
  onOpenChange: (open: boolean) => void
  onChange: (value: string) => void
}

const ENGINE_OPTIONS: readonly SettingOption[] = [
  { value: 'claude', label: 'Claude Code' },
  { value: 'codex', label: 'Codex' },
]

// The value of options that pin nothing: an unlisted default and "Loading…".
const UNSET = ''

function SettingValue({
  prefix,
  children,
}: {
  prefix: string | undefined
  children: ReactNode
}) {
  return (
    <>
      {prefix === undefined ? null : (
        <span className="new-session-setting-prefix">{prefix}</span>
      )}
      <span className="new-session-setting-value">{children}</span>
    </>
  )
}

function SettingField({
  label,
  prefix,
  value,
  options,
  isMobile,
  disabled,
  open,
  autoFocus,
  triggerRef,
  onOpenChange,
  onChange,
}: SettingFieldProps) {
  if (isMobile) {
    return (
      <label className="new-session-setting is-native">
        <SettingValue prefix={prefix}>
          <select
            aria-label={label}
            autoFocus={autoFocus}
            disabled={disabled}
            onChange={(event) => {
              onChange(event.currentTarget.value)
            }}
            ref={triggerRef}
            value={value}
          >
            {options.map((option) => (
              <option key={option.value} value={option.value}>
                {option.label}
              </option>
            ))}
          </select>
        </SettingValue>
        <ChevronDown aria-hidden="true" size={14} />
      </label>
    )
  }

  return (
    <Select
      onOpenChange={onOpenChange}
      onValueChange={(next) => {
        if (typeof next === 'string') onChange(next)
      }}
      open={open}
      value={value}
    >
      <SelectTrigger
        aria-label={label}
        autoFocus={autoFocus}
        className="new-session-setting"
        disabled={disabled}
        iconClassName="new-session-setting-icon"
        {...(triggerRef === undefined ? {} : { ref: triggerRef })}
      >
        <SettingValue prefix={prefix}>
          {options.find((option) => option.value === value)?.label ?? value}
        </SettingValue>
      </SelectTrigger>
      <SelectContent
        align="start"
        alignItemWithTrigger={false}
        aria-label={label}
        className="new-session-popup new-session-select-popup"
        // Keeps the focus trap of the palette from pulling focus back. Only
        // while open: Base UI leaves a closed list mounted once focused.
        {...(open ? { 'data-covers-focus-traps': '' } : {})}
        sideOffset={6}
      >
        {options.map((option) => (
          <SelectItem
            className="new-session-select-item"
            key={option.value}
            value={option.value}
          >
            {option.label}
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  )
}

// Keeps focus on a control whose element is replaced by another kind.
function useKeptFocus() {
  const nodeRef = useRef<HTMLElement | null>(null)
  const hadFocus = useRef(false)
  const ref = useCallback((node: HTMLElement | null) => {
    if (node === null) return
    nodeRef.current = node
    if (hadFocus.current) node.focus()
    hadFocus.current = false
    return () => {
      hadFocus.current = document.activeElement === node
    }
  }, [])
  return { ref, nodeRef }
}

export function NewSessionSettings({
  state,
  isMobile,
  disabled,
  openSetting,
  focusedSetting,
  onOpenSettingChange,
}: NewSessionSettingsProps) {
  const model = useKeptFocus()
  const engine: SessionEngine = state.engine
  const options = state.engineOptions[engine]
  const failed = options.error !== null
  const loading = !failed && options.modelOptions === null
  const models = options.modelOptions?.models ?? []
  const defaultModel = options.modelOptions?.defaultModel ?? null
  const efforts = options.activeModelOption?.efforts ?? []
  const defaultEffort = options.activeModelOption?.defaultEffort ?? null

  // A default that is not listed gets its own row, whose UNSET value keeps the
  // default unpinned.
  const choices = (
    listed: readonly SettingOption[],
    defaultValue: string | null,
    selected: string | null,
    unlistedLabel: string,
  ) => {
    const hasDefault = listed.some(({ value }) => value === defaultValue)
    if (failed || loading) {
      return {
        value: UNSET,
        options: [{ value: UNSET, label: loading ? 'Loading…' : 'Default' }],
      }
    }
    return {
      value: selected ?? (hasDefault ? (defaultValue ?? UNSET) : UNSET),
      options: hasDefault
        ? listed.map((option) =>
            option.value === defaultValue
              ? { ...option, label: `${option.label} (default)` }
              : option,
          )
        : [{ value: UNSET, label: unlistedLabel }, ...listed],
    }
  }
  const modelChoices = choices(
    models.map(({ id, label }) => ({ value: id, label })),
    defaultModel,
    options.selectedModel,
    defaultModel === null ? 'Default' : `${defaultModel} (default)`,
  )
  const effortChoices = choices(
    efforts.map((effort) => ({ value: effort, label: effort })),
    defaultEffort,
    options.selectedEffort,
    'Default',
  )

  const fieldProps = (setting: NewSessionSetting) => ({
    isMobile,
    disabled,
    open: openSetting === setting,
    autoFocus: focusedSetting === setting,
    onOpenChange: (open: boolean) => {
      onOpenSettingChange(open ? setting : null)
    },
  })
  // Loading and failed lists show placeholders, which must not replace the
  // saved choice.
  const choose = (
    apply: (value: string | null) => void,
    value: string,
    defaultValue: string | null,
  ) => {
    if (failed || loading) return
    apply(value === UNSET || value === defaultValue ? null : value)
  }

  return (
    <div
      className="new-session-settings"
      onKeyDown={(event) => {
        // Like a native <select>, a letter typed here (or in a list, which
        // bubbles here through its portal) must not run a window shortcut.
        if (event.key.length === 1 && !event.metaKey && !event.ctrlKey) {
          event.stopPropagation()
        }
      }}
    >
      <SettingField
        {...fieldProps('engine')}
        label="Engine"
        onChange={(value) => {
          state.setEngine(value === 'codex' ? 'codex' : 'claude')
        }}
        options={ENGINE_OPTIONS}
        value={engine}
      />
      {failed ? (
        <Popover
          modal
          onOpenChange={fieldProps('model').onOpenChange}
          open={openSetting === 'model'}
        >
          <PopoverTrigger
            aria-label="Model"
            autoFocus={focusedSetting === 'model'}
            className={`new-session-setting is-failed${isMobile ? ' is-mobile' : ''}`}
            disabled={disabled}
            ref={model.ref}
          >
            <SettingValue prefix={undefined}>Default</SettingValue>
            <ChevronDown aria-hidden="true" size={14} />
          </PopoverTrigger>
          <PopoverContent
            aria-label="Model"
            className="new-session-popup new-session-model-failed"
            data-covers-focus-traps=""
            initialFocus={false}
            sideOffset={6}
          >
            <p role="alert">
              Could not load models. Starts with the default model.
            </p>
            <button
              onClick={() => {
                // The list and its Retry are about to disappear.
                model.nodeRef.current?.focus()
                flushSync(() => {
                  onOpenSettingChange(null)
                  state.retryModelOptions(engine)
                })
              }}
              type="button"
            >
              Retry
            </button>
          </PopoverContent>
        </Popover>
      ) : (
        <SettingField
          {...fieldProps('model')}
          label="Model"
          onChange={(value) => {
            choose(
              (next) => {
                state.chooseModelFor(engine, next)
              },
              value,
              defaultModel,
            )
          }}
          options={modelChoices.options}
          triggerRef={model.ref}
          value={modelChoices.value}
        />
      )}
      <SettingField
        {...fieldProps('effort')}
        label="Effort"
        onChange={(value) => {
          choose(
            (next) => {
              state.chooseEffortFor(engine, next)
            },
            value,
            defaultEffort,
          )
        }}
        options={effortChoices.options}
        prefix="Effort"
        value={effortChoices.value}
      />
    </div>
  )
}
