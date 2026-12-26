import '#components/vibe-indicator.css'

import { Zap } from 'lucide-react'

import type { VibeMode } from '#types'
import { vibeModeIsOn } from '#vibe-mode'

type VibeIndicatorProps = {
  mode: VibeMode
  size?: number
  // Omit where the surrounding control already names the state.
  label?: string
}

export function VibeIndicator({ mode, size = 12, label }: VibeIndicatorProps) {
  if (!vibeModeIsOn(mode)) return null

  return (
    <span
      className="vibe-indicator"
      {...(label === undefined
        ? { 'aria-hidden': true }
        : { role: 'img', 'aria-label': label, title: label })}
    >
      <Zap
        aria-hidden="true"
        size={size}
        fill={mode.mode === 'inherited' ? 'none' : 'currentColor'}
        strokeWidth={2}
      />
    </span>
  )
}
