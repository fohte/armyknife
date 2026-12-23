import { type ReactNode, useState } from 'react'

import {
  createReferencedFiles,
  ReferencedFilesContext,
} from '#referenced-files'

export function ReferencedFilesProvider({ children }: { children: ReactNode }) {
  const [files] = useState(createReferencedFiles)
  return (
    <ReferencedFilesContext.Provider value={files}>
      {children}
    </ReferencedFilesContext.Provider>
  )
}
