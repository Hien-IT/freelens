# Contract: The Lookup of the Terminal's Shell

FR-001 to FR-008; research R1 to R4. Answered by `src/foundation/terminal_shell.rs`.

## The channel

| Channel                  | Kind | Dir | Request  | Answer             | Views |
| ------------------------ | ---- | --- | -------- | ------------------ | ----- |
| `look-up-terminal-shell` | req  | v→m | `string` | `{ shell, path? }` | all   |

The answer is never a failure: a file that cannot be read is not found. A
request that is not a string gets the messaging layer's refusal of a value it
cannot read (spec 002).

## The shell

The text when it is not empty. Otherwise the first that is not empty of:

1. the login shell of the account (`getpwuid_r` of the user, read at each
   request);
2. `SHELL` of the core's own environment;
3. `PTYSHELL` of the core's own environment;
4. `zsh`.

The same chooser gives the shell of the shell sync (spec 009) and the
terminal's shell (`terminal_shell`), with the saved setting in place of the
text.

## The file

| The shell   | Its candidates                                                                 |
| ----------- | ------------------------------------------------------------------------------ |
| empty       | none                                                                           |
| holds a `/` | the shell as given                                                             |
| no `/`      | `posix_join(dir, shell)` for each non-empty `dir` of the search path, in order |

A candidate qualifies when `metadata` (links followed) is a regular file and
`access(candidate, X_OK) == 0`. `path` is the first that qualifies, as
written; with none, the answer has no `path` member.

**The search path**: `PATH` of the shell sync's environment, waited for when
the shell sync is still running (at most its 30 s limit).

**`posix_join(dir, name)`**: Node's `path.posix.join`, that is
`normalize(dir + "/" + name)`:

| `dir`         | Result for `zsh` |
| ------------- | ---------------- |
| `/usr/bin`    | `/usr/bin/zsh`   |
| `/usr/bin/`   | `/usr/bin/zsh`   |
| `/usr//bin`   | `/usr/bin/zsh`   |
| `/usr/./bin`  | `/usr/bin/zsh`   |
| `/usr/../bin` | `/bin/zsh`       |
| `/..`         | `/zsh`           |
| `.`           | `zsh`            |
| `bin`         | `bin/zsh`        |
| `../bin`      | `../bin/zsh`     |

Relative candidates resolve against the core's working directory.

## Examples

With the login shell `/bin/zsh`, `SHELL=/bin/bash`, and the search path
`/opt/homebrew/bin:/usr/bin:/bin`:

| Text                     | Answer                                                                                     |
| ------------------------ | ------------------------------------------------------------------------------------------ |
| `""`                     | `{ "shell": "/bin/zsh", "path": "/bin/zsh" }`                                              |
| `zsh`                    | `{ "shell": "zsh", "path": "/bin/zsh" }` when `/opt/homebrew/bin` and `/usr/bin` have none |
| `/bin/zsh`               | `{ "shell": "/bin/zsh", "path": "/bin/zsh" }`                                              |
| `freelens-no-such-shell` | `{ "shell": "freelens-no-such-shell" }`                                                    |
| `/etc/hosts`             | `{ "shell": "/etc/hosts" }`                                                                |
| `/usr/bin`               | `{ "shell": "/usr/bin" }`                                                                  |
| `" zsh"`                 | `{ "shell": " zsh" }`                                                                      |

## What the lookup does not do

It starts no process, writes no file, logs nothing of the answer, and keeps
nothing between requests.
