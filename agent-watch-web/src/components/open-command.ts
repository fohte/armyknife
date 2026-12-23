// A command whose frame is open, and that frame. Escape there only closes the
// frame, so what holds a command must leave the key to them.
export const OPEN_COMMAND =
  '.command-code[aria-expanded="true"], .command-popover'
