// Not `spyOn`: Storybook reads `Date.now` to log a spy call, which recurses.
export const clockAt = (hours: number, minutes: number) => () => {
  const { now } = Date
  Date.now = () => new Date(2030, 4, 2, hours, minutes).getTime()
  return () => {
    Date.now = now
  }
}
