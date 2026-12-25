import '#components/own-message-loading.css'

// Stands for the top lines of the conversation while a move to a message of
// yours waits for it to load.
export function OwnMessageLoading() {
  return (
    <div
      className="own-message-loading"
      role="status"
      aria-label="Loading your message"
    >
      <div aria-hidden="true" />
      <div aria-hidden="true" />
      <div aria-hidden="true" />
    </div>
  )
}
