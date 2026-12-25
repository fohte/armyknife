import { createContext } from 'react'

import type { SettledCard } from '#components/settled-outcome'

// Non-null around the card of a settled item, which can no longer be answered or
// start a command. Its text fields stay enabled: disabling a focused one would drop the focus and
// move on from the item.
export const SettledCardContext = createContext<SettledCard | null>(null)
