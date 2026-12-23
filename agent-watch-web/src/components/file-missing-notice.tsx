// The card and the file view each lay it out with their own class.
export function FileMissingNotice({ className }: { className: string }) {
  return (
    <div className={className} role="status">
      <strong>This file no longer exists</strong>
      <div>
        It may have been moved or deleted since the message was written.
      </div>
    </div>
  )
}
