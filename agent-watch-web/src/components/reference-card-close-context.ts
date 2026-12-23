import { createContext } from 'react'

// Closes the card or sheet around what is inside it. Does nothing outside one.
export const ReferenceCardCloseContext = createContext<() => void>(
  () => undefined,
)
