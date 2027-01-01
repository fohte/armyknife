import type { VibeMode } from '#types'

export function isVibeMode(value: unknown): value is VibeMode {
  if (!isRecord(value)) return false
  const mode = value['mode']
  const parentTitle = value['parentTitle']
  return (
    mode === 'disabled' ||
    mode === 'repo_disabled' ||
    (mode === 'enabled' &&
      (parentTitle === undefined || typeof parentTitle === 'string')) ||
    (mode === 'inherited' && typeof parentTitle === 'string')
  )
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null
}

export function vibeModeLabel(mode: VibeMode) {
  switch (mode.mode) {
    case 'enabled':
      return 'Vibe on'
    case 'inherited':
      return 'Vibe on · inherited'
    case 'disabled':
      return 'Vibe off'
    case 'repo_disabled':
      return 'Vibe unavailable'
  }
}

export function vibeModeShortLabel(mode: VibeMode) {
  switch (mode.mode) {
    case 'enabled':
      return 'On'
    case 'inherited':
      return 'On · inherited'
    case 'disabled':
      return 'Off'
    case 'repo_disabled':
      return 'Unavailable'
  }
}

export function vibeModeIsOn(mode: VibeMode) {
  return mode.mode === 'enabled' || mode.mode === 'inherited'
}

// For the conversation header's bolt: no visible text there names the parent.
export function vibeModeTitleMarkLabel(mode: VibeMode) {
  if (mode.mode === 'inherited') {
    return `${vibeModeLabel(mode)}, from ${mode.parentTitle}`
  }
  if (mode.mode === 'enabled' && mode.parentTitle !== undefined) {
    return `${vibeModeLabel(mode)}, also on in ${mode.parentTitle}`
  }
  return vibeModeLabel(mode)
}

export function vibeModeRowMarkLabel(mode: VibeMode) {
  return mode.mode === 'inherited'
    ? 'Vibe mode on, inherited from a parent session'
    : 'Vibe mode on'
}

export function vibeModeHeading(mode: VibeMode) {
  switch (mode.mode) {
    case 'enabled':
      return 'Vibe mode is on'
    case 'inherited':
      return 'Vibe mode is on · inherited'
    case 'disabled':
      return 'Vibe mode is off'
    case 'repo_disabled':
      return 'Vibe mode is unavailable'
  }
}

export function vibeModeOnDescription(repoName: string) {
  return `This session may merge PRs and submit without human review in ${repoName}. Child sessions it launches while vibe mode is on inherit it.`
}

export function vibeModeReason(mode: VibeMode, repo: string) {
  const repoName = repo === '' ? 'this repository' : repo
  switch (mode.mode) {
    case 'enabled':
      return mode.parentTitle === undefined
        ? vibeModeOnDescription(repoName)
        : `Set on this session. ${mode.parentTitle} also has it on, so after you turn it off here it stays on (inherited).`
    case 'inherited':
      return `Inherited from the parent session ${mode.parentTitle}. Turn it on here too to keep it on after that session turns it off.`
    case 'disabled':
      return `Turn it on to let this session merge PRs and submit without human review in ${repoName}. Child sessions it launches while vibe mode is on inherit it.`
    case 'repo_disabled':
      return `${repo === '' ? 'This repository' : repo} does not allow vibe mode, so it cannot be turned on here. Change the repository setting to allow it.`
  }
}

export function vibeModeChange(mode: VibeMode) {
  switch (mode.mode) {
    case 'enabled':
      return {
        enabled: false,
        actionLabel:
          mode.parentTitle === undefined ? 'Turn off' : 'Turn off here',
      }
    case 'inherited':
      return { enabled: true, actionLabel: 'Turn on here' }
    case 'disabled':
      return { enabled: true, actionLabel: 'Turn on' }
    case 'repo_disabled':
      return { enabled: false, actionLabel: '' }
  }
}
