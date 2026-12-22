import { useEffect } from 'react'

import { startFreezeProfiler } from '#freeze-profiler'

export function useAppWindowEffects() {
  useEffect(() => startFreezeProfiler(), [])

  useEffect(() => {
    const preventFileNavigation = (event: DragEvent) => {
      if (!Array.from(event.dataTransfer?.types ?? []).includes('Files')) {
        return
      }
      event.preventDefault()
    }

    window.addEventListener('dragover', preventFileNavigation, true)
    window.addEventListener('drop', preventFileNavigation, true)
    return () => {
      window.removeEventListener('dragover', preventFileNavigation, true)
      window.removeEventListener('drop', preventFileNavigation, true)
    }
  }, [])
}
