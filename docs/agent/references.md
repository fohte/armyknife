# Reference notation

Write identifiers in the forms below, the same way everywhere: conversation messages, peer notifications, session status notes, and proposal and todo text. Only text that goes on GitHub follows GitHub's notation instead.

| Item                                    | Notation                                                                             | Example                                                          |
| --------------------------------------- | ------------------------------------------------------------------------------------ | ---------------------------------------------------------------- |
| tq task                                 | `tq-<number>`: lowercase, with a hyphen and no `#`                                   | `tq-1234`                                                        |
| GitHub issue or pull request            | `<owner>/<repo>#<number>`, even within the same repository                           | `example-org/example-app#123`                                    |
| Session                                 | The full 36-character session ID                                                     | `123e4567-e89b-12d3-a456-426614174000`                           |
| Proposal or todo of the writing session | `proposal-<number>` or `todo-<number>`                                               | `proposal-4`, `todo-2`                                           |
| Proposal or todo of another session     | `<session-id>/` followed by the form above                                           | `123e4567-e89b-12d3-a456-426614174000/proposal-4`                |
| File                                    | The path from the repository root in backticks, optionally with a line or line range | `path/to/file.rs`, `path/to/file.rs:12`, `path/to/file.rs:12-20` |

A bare number does not say what kind of item it names or which repository it belongs to. Proposals and todos are numbered separately per session and per kind, so one is identified only when both are known.
