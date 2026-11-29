import '#components/message-actions.css'

export function MessageActionsFeedback({ message }: { message: string }) {
  return (
    <span className="message-actions-feedback" role="status">
      {message}
    </span>
  )
}
