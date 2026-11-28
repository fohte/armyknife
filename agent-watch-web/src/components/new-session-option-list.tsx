import { type ReactNode, useEffect, useRef } from 'react'

import type { SessionEngine } from '#new-session-api'
import type { NewSessionRow } from '#new-session-rows'
import type { NewSessionState } from '#use-new-session'

type NewSessionOptionListProps = {
  state: NewSessionState
  activeRow: NewSessionRow
  id: string
  isMobile: boolean
  onRowChange: (row: NewSessionRow) => void
  onStart: (engine: SessionEngine) => void
}

const ENGINE_LABEL: Record<SessionEngine, string> = {
  claude: 'Claude Code',
  codex: 'Codex',
}

function directoryName(path: string) {
  return path.split('/').filter(Boolean).at(-1) ?? path
}

export function NewSessionOptionList({
  state,
  activeRow,
  id,
  isMobile,
  onRowChange,
  onStart,
}: NewSessionOptionListProps) {
  const activeOptionRef = useRef<HTMLDivElement>(null)
  const engines: SessionEngine[] = isMobile
    ? ['claude', 'codex']
    : [state.engine]

  useEffect(() => {
    activeOptionRef.current?.scrollIntoView({ block: 'nearest' })
  }, [activeRow, state.engine])

  const renderOption = (
    engine: SessionEngine,
    row: NewSessionRow,
    content: ReactNode,
  ) => {
    const active = state.engine === engine && activeRow === row
    return (
      <div
        key={`${engine}:${row}`}
        ref={active ? activeOptionRef : undefined}
        id={`${id}-${engine}-${row}`}
        aria-selected={active}
        className={`new-session-option${active ? ' is-active' : ''}`}
        role="option"
        onClick={() => {
          if (state.engine !== engine) state.setEngine(engine)
          onRowChange(row)
        }}
      >
        <span className="new-session-option-label">{content}</span>
        {active && !isMobile ? (
          <kbd>{row === 'engine' ? '↵' : '←→'}</kbd>
        ) : null}
      </div>
    )
  }

  return (
    <div
      aria-label="Engine and options"
      className="new-session-option-list"
      id={id}
      onMouseDown={(event) => {
        event.preventDefault()
      }}
      role="listbox"
    >
      <h2>START WITH</h2>
      {(['claude', 'codex'] as const).map((engine) => (
        <div
          key={engine}
          id={`${id}-${engine}-engine`}
          aria-selected={state.engine === engine && activeRow === 'engine'}
          className={`new-session-option${state.engine === engine && activeRow === 'engine' ? ' is-active' : ''}`}
          role="option"
          ref={
            state.engine === engine && activeRow === 'engine'
              ? activeOptionRef
              : undefined
          }
          onClick={() => {
            onStart(engine)
          }}
        >
          <span className="new-session-option-label">
            <strong>{ENGINE_LABEL[engine]}</strong>
            {state.selectedDirectory === null ? null : (
              <small>in {directoryName(state.selectedDirectory.path)}</small>
            )}
          </span>
          {state.engine === engine && activeRow === 'engine' && !isMobile ? (
            <kbd>↵</kbd>
          ) : null}
        </div>
      ))}
      {engines.map((engine) => {
        const options = state.engineOptions[engine]
        const modelOptions = options.modelOptions
        const models = modelOptions?.models ?? []
        const defaultModel = modelOptions?.defaultModel ?? null
        const selectedModel = options.selectedModel ?? defaultModel
        const hasDefaultModel = models.some(
          ({ id: modelId }) => modelId === defaultModel,
        )
        const defaultModelLabel =
          defaultModel === null
            ? null
            : (models.find(({ id: modelId }) => modelId === defaultModel)
                ?.label ?? 'Default')
        const activeModel = options.activeModelOption
        const efforts = activeModel?.efforts ?? []
        const defaultEffort = activeModel?.defaultEffort ?? null
        const selectedEffort = options.selectedEffort ?? defaultEffort
        const hasDefaultEffort =
          defaultEffort !== null && efforts.includes(defaultEffort)
        const setEngineRow = (row: NewSessionRow) => {
          if (state.engine !== engine) state.setEngine(engine)
          onRowChange(row)
        }
        return (
          <section className="new-session-option-group" key={engine}>
            <h2>{ENGINE_LABEL[engine].toUpperCase()} OPTIONS</h2>
            {renderOption(
              engine,
              'worktree',
              <>
                <span>New worktree from main</span>
                <span className="new-session-option-values">
                  {([false, true] as const).map((value) => (
                    <button
                      key={String(value)}
                      aria-checked={state.worktree === value}
                      className={
                        state.worktree === value ? 'is-value-selected' : ''
                      }
                      onClick={(event) => {
                        event.stopPropagation()
                        setEngineRow('worktree')
                        state.setWorktree(value)
                      }}
                      role="radio"
                      type="button"
                    >
                      {value ? 'on' : 'off'}
                    </button>
                  ))}
                </span>
              </>,
            )}
            {options.error === null ? null : (
              <p className="new-session-option-feedback" role="alert">
                {options.error}
              </p>
            )}
            {renderOption(
              engine,
              'model',
              <>
                <span>Model</span>
                <span className="new-session-option-values">
                  {modelOptions !== null && !hasDefaultModel ? (
                    <button
                      aria-checked={options.selectedModel === null}
                      className={
                        options.selectedModel === null
                          ? 'is-value-selected'
                          : ''
                      }
                      onClick={(event) => {
                        event.stopPropagation()
                        setEngineRow('model')
                        state.chooseModelFor(engine, null)
                      }}
                      role="radio"
                      type="button"
                    >
                      Default
                    </button>
                  ) : null}
                  {models.map((model) => (
                    <button
                      key={model.id}
                      aria-checked={selectedModel === model.id}
                      className={
                        selectedModel === model.id ? 'is-value-selected' : ''
                      }
                      onClick={(event) => {
                        event.stopPropagation()
                        setEngineRow('model')
                        state.chooseModelFor(
                          engine,
                          model.id === defaultModel ? null : model.id,
                        )
                      }}
                      role="radio"
                      type="button"
                    >
                      {model.label}
                    </button>
                  ))}
                  {models.length === 0 && options.isLoading ? (
                    <span>Loading…</span>
                  ) : null}
                </span>
                {defaultModelLabel === null ? null : (
                  <small className="new-session-option-default">
                    default {defaultModelLabel}
                  </small>
                )}
              </>,
            )}
            {renderOption(
              engine,
              'effort',
              <>
                <span>Effort</span>
                <span className="new-session-option-values">
                  {activeModel === undefined ? (
                    <span>
                      {options.isLoading ? 'Loading…' : 'Unavailable'}
                    </span>
                  ) : (
                    <>
                      {!hasDefaultEffort ? (
                        <button
                          aria-checked={options.selectedEffort === null}
                          className={
                            options.selectedEffort === null
                              ? 'is-value-selected'
                              : ''
                          }
                          onClick={(event) => {
                            event.stopPropagation()
                            setEngineRow('effort')
                            state.chooseEffortFor(engine, null)
                          }}
                          role="radio"
                          type="button"
                        >
                          Default
                        </button>
                      ) : null}
                      {efforts.map((effort) => (
                        <button
                          key={effort}
                          aria-checked={selectedEffort === effort}
                          className={
                            selectedEffort === effort ? 'is-value-selected' : ''
                          }
                          onClick={(event) => {
                            event.stopPropagation()
                            setEngineRow('effort')
                            state.chooseEffortFor(
                              engine,
                              effort === activeModel.defaultEffort
                                ? null
                                : effort,
                            )
                          }}
                          role="radio"
                          type="button"
                        >
                          {effort}
                        </button>
                      ))}
                    </>
                  )}
                </span>
                {defaultEffort === null ? null : (
                  <small className="new-session-option-default">
                    default {defaultEffort}
                  </small>
                )}
              </>,
            )}
          </section>
        )
      })}
    </div>
  )
}
