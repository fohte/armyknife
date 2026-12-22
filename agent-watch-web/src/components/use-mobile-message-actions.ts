import { useCallback, useEffect, useState } from 'react'

export function useMobileMessageActions(isMobile: boolean) {
  const [activeIndex, setActiveIndex] = useState<number | null>(null)
  const toggle = useCallback((index: number | null) => {
    setActiveIndex((current) =>
      index === null || current === index ? null : index,
    )
  }, [])
  useEffect(() => {
    if (!isMobile || activeIndex === null) return
    const closeOnOutsidePointerDown = (event: PointerEvent) => {
      const target = event.target
      if (
        !(target instanceof Element) ||
        target.closest('.message-actions-toolbar') === null
      ) {
        setActiveIndex(null)
      }
    }
    document.addEventListener('pointerdown', closeOnOutsidePointerDown, true)
    return () => {
      document.removeEventListener(
        'pointerdown',
        closeOnOutsidePointerDown,
        true,
      )
    }
  }, [isMobile, activeIndex])
  return { activeIndex, toggle }
}
