import '#components/command-palette.css'

import { useEffect, useMemo, useRef, useState } from 'react'

import {
  buildCommandPaletteGroups,
  buildPickedSessionGroups,
  type PaletteItem,
  type PaletteScope,
  type PickedPaletteItem,
} from '#command-palette-model'
import {
  getCommandPaletteModifierLabel,
  getCommandPaletteShortcut,
} from '#command-palette-shortcut'
import {
  getCommandPaletteActions,
  type PaletteAction,
} from '#components/command-palette-actions'
import { CommandPaletteActionsMenu } from '#components/command-palette-actions-menu'
import { CommandPaletteChip } from '#components/command-palette-chip'
import { CommandPaletteHints } from '#components/command-palette-hints'
import { CommandPaletteResults } from '#components/command-palette-results'
import { isImeKey } from '#components/compose-keys'
import { RestartSessionConfirmation } from '#components/restart-session-confirmation'
import { useCopySessionId } from '#components/use-copy-session-id'
import { useRestartCapability } from '#components/use-restart-capability'
import type { SessionOperation } from '#session-operation-types'
import type { Session } from '#types'

type CommandPaletteProps = {
  sessions: readonly Session[]
  recentSessionIds: readonly string[]
  initialQuery?: string
  initialScope?: PaletteScope
  initialActionItemId?: string
  initialPickedItemId?: string
  mobile?: boolean
  pendingFocusSessionId?: string | null
  onClose: () => void
  onCloseSession: (id: string) => void
  onRestartSession: (
    operation: Extract<SessionOperation, { type: 'restart' }>,
  ) => void
  onOpenSession: (id: string) => void
  onOpenSessionBeside: (id: string) => void
  onLater: (id: string) => void
  onOpenInTerminal: (id: string) => void
  onRunCommand: (command: Extract<PaletteItem, { type: 'command' }>) => void
}

// A task or project whose sessions the palette is listing. `back` is the list it
// was picked from.
type Picked = {
  item: PickedPaletteItem
  back: { query: string; scope: PaletteScope }
}

const SCOPES: Array<{ key: PaletteScope; label: string }> = [
  { key: 'all', label: 'All' },
  { key: 'sessions', label: 'Sessions' },
  { key: 'tasks', label: 'tq tasks' },
  { key: 'projects', label: 'Projects' },
  { key: 'commands', label: 'Commands' },
]

export function CommandPalette({
  sessions,
  recentSessionIds,
  initialQuery = '',
  initialScope = 'all',
  initialActionItemId,
  initialPickedItemId,
  mobile = false,
  pendingFocusSessionId = null,
  onClose,
  onCloseSession,
  onRestartSession,
  onOpenSession,
  onOpenSessionBeside,
  onLater,
  onOpenInTerminal,
  onRunCommand,
}: CommandPaletteProps) {
  const [picked, setPicked] = useState<Picked | null>(() => {
    const item = [
      ...buildCommandPaletteGroups(sessions, '', 'tasks', []),
      ...buildCommandPaletteGroups(sessions, '', 'projects', []),
    ]
      .flatMap((group) => group.items)
      .find((item) => item.id === initialPickedItemId)
    return item?.type === 'task' || item?.type === 'project'
      ? { item, back: { query: initialQuery, scope: initialScope } }
      : null
  })
  const [query, setQuery] = useState(picked === null ? initialQuery : '')
  const [scope, setScope] = useState<PaletteScope>(
    picked === null ? initialScope : 'sessions',
  )
  const [activeIndex, setActiveIndex] = useState(0)
  const [actionsFor, setActionsFor] = useState<PaletteItem | null>(
    () =>
      sessions
        .filter((session) => session.id === initialActionItemId)
        .map((session) => ({
          type: 'session' as const,
          id: session.id,
          session,
        }))[0] ?? null,
  )
  const [activeActionIndex, setActiveActionIndex] = useState(0)
  const [restartConfirmationSession, setRestartConfirmationSession] =
    useState<Session | null>(null)
  const inputRef = useRef<HTMLInputElement>(null)
  const groups = useMemo(
    () =>
      picked === null
        ? buildCommandPaletteGroups(sessions, query, scope, recentSessionIds)
        : buildPickedSessionGroups(sessions, picked.item, query),
    [picked, query, recentSessionIds, scope, sessions],
  )
  const items = groups.flatMap((group) => group.items)
  const openBesideShortcut = getCommandPaletteShortcut(navigator.platform)
  const openBesideModifier = getCommandPaletteModifierLabel(openBesideShortcut)
  const canRestart = useRestartCapability(
    actionsFor?.type === 'session' ? actionsFor.session.id : null,
  )
  const actions = getCommandPaletteActions(actionsFor, canRestart)
  const action = actions[activeActionIndex]
  const { status: copyStatus, copySessionId } = useCopySessionId(
    actionsFor?.type === 'session' ? actionsFor.session.id : '',
  )
  const inputLabel =
    picked === null
      ? 'Jump to a session, tq task or project, or type > for commands'
      : 'Search its sessions'

  useEffect(() => {
    inputRef.current?.focus()
  }, [])

  useEffect(() => {
    if (restartConfirmationSession !== null) return
    if (actionsFor === null) {
      inputRef.current?.focus()
      return
    }
    document
      .querySelector<HTMLButtonElement>(
        '[data-palette-action-active="true"] button',
      )
      ?.focus()
  }, [actionsFor, activeActionIndex, restartConfirmationSession])

  useEffect(() => {
    setActiveIndex((index) => Math.min(index, Math.max(0, items.length - 1)))
  }, [items.length])

  useEffect(() => {
    document
      .querySelector<HTMLElement>('[data-palette-active="true"]')
      ?.scrollIntoView({ block: 'nearest' })
  }, [activeIndex, picked])

  function activate(item: PaletteItem | undefined) {
    if (item === undefined) return
    if (item.type === 'session') {
      onOpenSession(item.session.id)
      return
    }
    if (item.type === 'command') {
      onRunCommand(item)
      return
    }
    setPicked({ item, back: { query, scope } })
    setQuery('')
    setScope('sessions')
    setActiveIndex(0)
    // A clicked row unmounts and would take the focus with it.
    inputRef.current?.focus()
  }

  function unpick() {
    if (picked === null) return
    const { query, scope } = picked.back
    // The list may have changed meanwhile, so the row is found by its ID.
    const index = buildCommandPaletteGroups(
      sessions,
      query,
      scope,
      recentSessionIds,
    )
      .flatMap((group) => group.items)
      .findIndex((item) => item.id === picked.item.id)
    setActionsFor(null)
    setPicked(null)
    setQuery(query)
    setScope(scope)
    setActiveIndex(Math.max(0, index))
    inputRef.current?.focus()
  }

  function activateAction(action: PaletteAction | undefined) {
    if (action === undefined || actionsFor === null) return
    switch (action.id) {
      case 'open':
        if (actionsFor.type === 'session') onOpenSession(actionsFor.session.id)
        setActionsFor(null)
        return
      case 'open-beside':
        if (actionsFor.type === 'session') {
          onOpenSessionBeside(actionsFor.session.id)
        }
        setActionsFor(null)
        return
      case 'later':
        if (actionsFor.type === 'session') onLater(actionsFor.session.id)
        setActionsFor(null)
        return
      case 'copy':
        copySessionId()
        return
      case 'terminal':
        if (actionsFor.type === 'session') {
          onOpenInTerminal(actionsFor.session.id)
        }
        return
      case 'close':
        if (actionsFor.type === 'session') {
          onCloseSession(actionsFor.session.id)
        }
        setActionsFor(null)
        return
      case 'restart':
        if (actionsFor.type === 'session') {
          setRestartConfirmationSession(actionsFor.session)
        }
        setActionsFor(null)
        return
      case 'restart-when-idle':
        if (actionsFor.type === 'session') {
          onRestartSession({
            type: 'restart',
            sessionId: actionsFor.session.id,
            mode: 'whenIdle',
          })
        }
        setActionsFor(null)
        onClose()
        return
      case 'destination':
        activate(actionsFor)
        setActionsFor(null)
        return
      case 'command':
        if (actionsFor.type === 'command') onRunCommand(actionsFor)
        setActionsFor(null)
    }
  }

  function selectScope(nextScope: PaletteScope) {
    if (picked !== null && nextScope === 'sessions') return
    setActionsFor(null)
    setPicked(null)
    setScope(nextScope)
    setQuery((current) => current.trimStart().replace(/^[#@>]\s*/, ''))
    setActiveIndex(0)
  }

  return (
    <div
      className="command-palette-overlay"
      onMouseDown={(event) => {
        if (
          event.target instanceof Element &&
          event.target.closest('.restart-session-confirmation') !== null
        ) {
          return
        }
        onClose()
      }}
    >
      {restartConfirmationSession === null ? null : (
        <RestartSessionConfirmation
          mobile={mobile}
          session={restartConfirmationSession}
          onCancel={() => {
            setRestartConfirmationSession(null)
          }}
          onConfirm={() => {
            onRestartSession({
              type: 'restart',
              sessionId: restartConfirmationSession.id,
            })
            setRestartConfirmationSession(null)
            onClose()
          }}
        />
      )}
      <section
        aria-label="Jump to"
        aria-modal="true"
        className="command-palette"
        role="dialog"
        onMouseDown={(event) => {
          event.stopPropagation()
        }}
        onKeyDown={(event) => {
          if (actionsFor !== null) {
            if (event.key === 'Escape' || event.key === 'ArrowLeft') {
              event.preventDefault()
              setActionsFor(null)
              return
            }
            if (event.key === 'ArrowDown') {
              event.preventDefault()
              setActiveActionIndex((index) =>
                Math.min(actions.length - 1, index + 1),
              )
              return
            }
            if (event.key === 'ArrowUp') {
              event.preventDefault()
              setActiveActionIndex((index) => Math.max(0, index - 1))
              return
            }
            if (event.key === 'Enter') {
              event.preventDefault()
              activateAction(action)
              return
            }
          }
          if (event.key === 'Escape') {
            event.preventDefault()
            onClose()
          } else if (
            event.key === 'Backspace' &&
            picked !== null &&
            actionsFor === null &&
            query === '' &&
            !isImeKey(event)
          ) {
            event.preventDefault()
            unpick()
          } else if (
            event.key === 'ArrowDown' ||
            (event.ctrlKey && event.key === 'n')
          ) {
            event.preventDefault()
            setActiveIndex((index) => Math.min(items.length - 1, index + 1))
          } else if (
            event.key === 'ArrowUp' ||
            (event.ctrlKey && event.key === 'p')
          ) {
            event.preventDefault()
            setActiveIndex((index) => Math.max(0, index - 1))
          } else if (event.key === 'Enter') {
            event.preventDefault()
            const item = items[activeIndex]
            if (
              item?.type === 'session' &&
              event[openBesideShortcut.modifier]
            ) {
              onOpenSessionBeside(item.session.id)
            } else {
              activate(item)
            }
          } else if (event.key === 'ArrowRight') {
            const input = inputRef.current
            if (
              event.target === input &&
              (input.selectionStart !== input.value.length ||
                input.selectionStart !== input.selectionEnd)
            ) {
              return
            }
            event.preventDefault()
            const item = items[activeIndex]
            if (item !== undefined) {
              setActionsFor(item)
              setActiveActionIndex(0)
            }
          } else if (event.key === 'Tab') {
            event.preventDefault()
            if (picked !== null) return
            const currentIndex = SCOPES.findIndex((item) => item.key === scope)
            const offset = event.shiftKey ? -1 : 1
            const nextIndex =
              (currentIndex + offset + SCOPES.length) % SCOPES.length
            selectScope(SCOPES[nextIndex]?.key ?? 'all')
          }
        }}
      >
        <div className="command-palette-search">
          <span className="command-palette-search-icon" aria-hidden="true">
            ⌕
          </span>
          {picked === null ? null : (
            <CommandPaletteChip
              item={picked.item}
              mobile={mobile}
              onRemove={unpick}
            />
          )}
          <input
            ref={inputRef}
            aria-label={inputLabel}
            autoComplete="off"
            onChange={(event) => {
              const nextQuery = event.currentTarget.value
              setQuery(nextQuery)
              setActiveIndex(0)
              if (picked !== null) return
              const prefix = nextQuery.trimStart()[0]
              if (prefix === '#') setScope('tasks')
              if (prefix === '@') setScope('projects')
              if (prefix === '>') setScope('commands')
            }}
            placeholder={inputLabel}
            value={query}
          />
          <button
            className="command-palette-escape"
            onClick={onClose}
            type="button"
          >
            esc
          </button>
        </div>
        <div
          aria-label="Jump scope"
          className="command-palette-scopes"
          role="tablist"
        >
          {SCOPES.map((item) => (
            <button
              key={item.key}
              aria-selected={scope === item.key}
              className={scope === item.key ? 'is-active' : ''}
              onClick={() => {
                selectScope(item.key)
              }}
              role="tab"
              type="button"
            >
              {item.label}
            </button>
          ))}
        </div>
        <div
          aria-label="Jump results"
          className="command-palette-results"
          role="listbox"
        >
          {actionsFor !== null ? (
            <CommandPaletteActionsMenu
              item={actionsFor}
              actions={actions}
              activeIndex={activeActionIndex}
              pendingFocusSessionId={pendingFocusSessionId}
              copyStatus={copyStatus}
              onHover={setActiveActionIndex}
              onSelect={activateAction}
            />
          ) : (
            <CommandPaletteResults
              groups={groups}
              activeIndex={activeIndex}
              onHover={setActiveIndex}
              onSelect={activate}
            />
          )}
        </div>
        <CommandPaletteHints
          actionsOpen={actionsFor !== null}
          selectedType={items[activeIndex]?.type}
          picked={picked !== null}
          openBesideModifier={openBesideModifier}
        />
      </section>
    </div>
  )
}
