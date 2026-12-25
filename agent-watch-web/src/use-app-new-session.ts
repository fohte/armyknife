import { useNewSessionNavigation } from '#use-new-session-navigation'
import { useSessionLaunch } from '#use-session-launch'

type AppNewSessionOptions = Parameters<typeof useSessionLaunch>[0] &
  Omit<Parameters<typeof useNewSessionNavigation>[0], 'handOffSessionLaunch'>

// The new session screens, and the launch that they start.
export function useAppNewSession({
  backFromNewSession,
  closeMobileNav,
  navigate,
  ...launch
}: AppNewSessionOptions) {
  const { pendingLaunch, start, handOff } = useSessionLaunch(launch)
  const { closeNewSession, openNewSession } = useNewSessionNavigation({
    backFromNewSession,
    closeMobileNav,
    navigate,
    setCommandPaletteOpen: launch.setCommandPaletteOpen,
    handOffSessionLaunch: handOff,
  })
  return {
    pendingLaunch,
    startSessionLaunch: start,
    closeNewSession,
    openNewSession,
  }
}
