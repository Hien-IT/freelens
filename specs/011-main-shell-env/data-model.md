# Data Model: Main Shell Env

Phase 1 of [plan.md](./plan.md). Nothing here is stored: every value is
computed for one request and dropped.

## The lookup request

The value of `look-up-terminal-shell`: a JSON string, the text. Empty means
the user's default shell. Taken as it is: no trimming, no expansion
(FR-006). A value that is not a string is refused by the messaging layer
before the lookup runs (research R4).

## The lookup answer (`Lookup`)

| Field   | Type             | Rule                                                                                                    |
| ------- | ---------------- | ------------------------------------------------------------------------------------------------------- |
| `shell` | string           | the text when not empty; else the login shell, `SHELL`, `PTYSHELL`, `zsh`, the first not empty (FR-002) |
| `path`  | string, optional | the file a terminal would start (FR-003, FR-004); absent from the JSON when there is none (FR-001)      |

`shell` is empty only when the text is empty and every fallback is empty,
which `zsh` rules out.

## The search path

An ordered list of directories: the `PATH` of `ShellEnv::vars()`, split on
`:`, empty entries dropped. After a successful shell sync it is the login
shell's entries followed by the core's own, each once; after a failure, the
core's own `PATH`. Read at each lookup, after the shell sync has ended
(FR-005).

## A candidate

A path the lookup checks: the text itself when it holds a `/`, or
`posix_join(directory, text)` for each directory of the search path. It
qualifies when it is a regular file after links are followed and `access(2)`
grants execute to the user. The first that qualifies is the answer's `path`,
written as the candidate, never resolved (FR-003).

## The environment of a login shell (`LoginEnvironment`)

| Field   | Type             | Rule                                                                                               |
| ------- | ---------------- | -------------------------------------------------------------------------------------------------- |
| `shell` | string           | the shell it was read for                                                                          |
| `vars`  | `Arc<Env>`       | the shell's printed environment, overrides reset, unmerged; or the shell sync's merged environment |
| `error` | string, optional | the shell sync's failure text when `vars` is the shell sync's environment (FR-010)                 |

Read anew at each call (FR-011). Never logged, never sent to a view.

## The shell environment handle (`ShellEnv`)

The existing handle of spec 009, changed in one field:

| Field                    | Before                      | After                                                                                                                 |
| ------------------------ | --------------------------- | --------------------------------------------------------------------------------------------------------------------- |
| process groups of shells | `group: Mutex<Option<i32>>` | `groups: Mutex<HashSet<i32>>`: the shell sync's and every read's shell                                                |
| a read's base            | none                        | `own: Mutex<Option<Arc<Env>>>`: the core's own environment with the synced `PATH`, set before the shell sync's result |

### States of one read

```text
waiting for the shell sync ──► running the shell ──► read      (vars: printed, error: none)
                                       │
                                       ├──► failed    (vars: merged, error: spawn / exit / blocked)
                                       └──► timed out (group killed; vars: merged, error: timeout)
```

A read's process group is in `groups` while the shell runs, and leaves it
when the shell ends or is killed. `stop()` kills every group in the set.
