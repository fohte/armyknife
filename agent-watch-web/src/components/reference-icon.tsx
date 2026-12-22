// A state is told apart by shape as well as color, so its icon path travels with them.
export type ReferenceState = { icon: string; color: string; label: string }

export function ReferenceIcon({
  path,
  label,
  color,
  className,
}: {
  path: string
  label?: string | undefined
  color?: string | undefined
  className?: string | undefined
}) {
  return (
    <svg
      {...(label === undefined
        ? { 'aria-hidden': true }
        : { role: 'img', 'aria-label': label })}
      className={className}
      width="13"
      height="13"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      style={{ color }}
    >
      <path d={path} />
    </svg>
  )
}
