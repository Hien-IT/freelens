# Feature Specification: Main Shell Env

**Feature Branch**: `spec/tauri-port`

**Created**: 2026-11-28

**Status**: Draft

**Input**: User description: "In the macOS build, the shell a terminal starts with is looked up as in the Electron build, from the shell set in the preferences or the user's default shell. Success: every channel of main-shell-env in the list from specs/002-messaging-for-tauri is answered by the new core; the behaviour checked by the existing tests of this area holds; for the default shell, a shell set by name and one set by path, the answer is the same as the Electron build's, and the time to answer is no longer."

In this specification:

- **The Electron build**, **the Tauri build**, **the core** and **a view** are
  as in `specs/007-main-foundation/spec.md`. "The macOS build" of the input is
  the Tauri build. **The main window** and **a cluster frame** are the views of
  `specs/004-cluster-frames/spec.md`. **The shell sync** and **the channel
  list** are as in `specs/009-main-cluster-connection/spec.md`.
- **The shell setting** is the Terminal Shell Path preference of the
  settings (`shell` in `lens-user-store`). **The text** of a lookup is what a
  view sends for it: the shell setting as the field shows it, which may not be
  saved yet, or the empty text.
- **The lookup** is what the Electron build's main side does for
  `look-up-terminal-shell` (`features/terminal-shell-lookup`): it takes the
  shell a terminal would start for the text, and the file a terminal would
  start for that shell, if there is one, and answers both.
- **The user's default shell** is the shell the Electron build starts when the
  shell setting is empty: the login shell of the user's account in the
  system's user database, else `SHELL` of the application's own environment,
  else its `PTYSHELL`, else `zsh`.
- **A shell set by name** is a text without `/`, such as `fish`; **a shell set
  by path** is a text with a `/`, such as `/bin/zsh`. **The default shell**
  of the input is the lookup of the empty text.
- **The search path** is the `PATH` the Electron build looks a shell set by
  name up on: that of its own process after the shell sync, which is the login
  shell's `PATH` entries followed by the application's own, or the
  application's own when the shell sync failed.
- **The terminal's shell** is the shell a terminal starts now in the Electron
  build (`get-user-shell` of `main/kube-tools`): the shell setting as saved,
  else the user's default shell.
- **The environment of a login shell** is what the Electron build's
  `compute-user-shell-environment` of `main/kube-tools` gives the terminals:
  the environment a login shell of a given shell prints, read as the shell
  sync reads it, or, when it cannot be read, the application's own
  environment as the shell sync left it, with the reason.
- **The channels of main-shell-env** are the rows of the section
  "main-shell-env" of the channel list: `look-up-terminal-shell`. Spec 009
  moved `shell-sync-failed-channel` to main-cluster-connection, with the
  shell sync.
- **The existing tests of this area** are the unit tests of the main side of
  the Electron build under the directories R9 of
  `specs/001-tauri-shell-spike/research.md` gives main-shell-env that spec 009
  did not take over: the cases "on macOS and Linux" of
  `features/terminal-shell-lookup/main/__tests__/look-up-terminal-shell.test.ts`,
  under `packages/core/src`. Left out are the cases "on Windows", which have
  no counterpart on macOS, and the tests of the shell sync under
  `features/shell-sync`, which spec 009 took over. The environment of a login
  shell has no unit test of its own in the Electron build.

## Clarifications

### Session 2026-11-28

- Q: Does this feature also give the terminals of spec 005 the environment of a login shell of a given shell, as the Electron build's `compute-user-shell-environment` does, which spec 005 (FR-008) and spec 010 (Assumptions) leave to main-shell-env? → A: Yes: the core reads the environment of a login shell of a given shell, the terminal's shell by default, and gives its own environment with the reason when it cannot be read. It has no caller until spec 005 and is checked by tests of the core; reusing an environment per shell stays with spec 005 (FR-009 to FR-011).
- Q: The Tauri build's time from a view's lookup to its answer cannot be read below WebKit's 1 ms: its median is under 1 ms and its mean 0.16 to 0.20 ms, against a median of 0.1 to 0.2 ms and a mean of 0.07 to 0.22 ms in the Electron build. The core's own work is under 30 µs; the rest is the round trip of spec 002's messaging. Which time does SC-002 hold to? → A: The core's own work, held to the Electron build's end-to-end median; both end-to-end medians are recorded beside spec 002's round trip, and making the messaging faster is work of its own, not of this feature (SC-002).

## User Scenarios & Testing _(mandatory)_

The people served by this feature are the users of the Tauri build, who must
learn, as in the Electron build, which shell their terminals will start and
whether a shell they set can be started at all; and the maintainers of the
port, whose terminal of spec 005 starts the shell this lookup names, from the
environment of a login shell this feature reads. Users of the Electron build
see no change.

### User Story 1 - Know whether a terminal can start the shell set (Priority: P1)

A user sets the Terminal Shell Path to a shell by name or by path and leaves
the field. The application says which file terminals will start, or that the
shell was not found, with the same answer as the Electron build.

**Why this priority**: The input names it, and a shell set by name and one set
by path are two of its three cases. A wrong answer either hides a broken
setting until a terminal fails to start, or warns about a setting that works.

**Independent Test**: On one machine and one account, send
`look-up-terminal-shell` from a view of each build with the same texts (a
shell on the search path by name, the same shell by path, a name no directory
of the search path has, a file that cannot be executed, a directory, a path
that does not exist) and compare the answers.

**Acceptance Scenarios**:

1. **Given** a text naming a shell that a directory of the search path holds as
   an executable file, **When** the lookup runs, **Then** the answer names the
   text as the shell and the file of the first such directory as the path.
2. **Given** a text that is the path of an executable file, **When** the
   lookup runs, **Then** the answer names the text both as the shell and as
   the path.
3. **Given** a text that names no executable file (no directory of the search
   path has it, the file cannot be executed, or it is a directory), **When**
   the lookup runs, **Then** the answer names the text as the shell and has
   no path.
4. **Given** the same text, machine, account and search path, **When** each
   build answers it, **Then** the two answers are equal.

---

### User Story 2 - See the default shell (Priority: P2)

A user who has not set a shell sees, in the empty field, the shell terminals
start for them, and whether it is found, as in the Electron build.

**Why this priority**: The input names it as the first of its three cases.
Most users leave the setting empty, so this is the answer most of them see.

**Independent Test**: With the empty text, send the lookup from a view of each
build, for an account whose login shell differs from `SHELL` of the
application's environment, and compare the answers.

**Acceptance Scenarios**:

1. **Given** the empty text, **When** the lookup runs, **Then** the shell of
   the answer is the user's default shell, and the path is looked up for it as
   for any other text.
2. **Given** an account whose login shell differs from `SHELL`, **When** the
   empty text is looked up, **Then** the answer names the login shell, as in
   the Electron build.
3. **Given** an account without a login shell, **When** the empty text is
   looked up, **Then** the answer names `SHELL`, else `PTYSHELL`, else `zsh`,
   of the application's own environment.

---

### User Story 3 - The core answers every channel of main-shell-env (Priority: P3)

A maintainer checks the section "main-shell-env" of the channel list and finds
each channel answered by the core, with the behaviour the existing tests of
this area check.

**Why this priority**: The input makes it a measure of success, and spec 005
waits for main-shell-env (R9 of spec 001).

**Independent Test**: Run the tests of the core, and send each channel of the
section from a view of the Tauri build.

**Acceptance Scenarios**:

1. **Given** the Tauri build, **When** the main window sends
   `look-up-terminal-shell`, **Then** it gets the answer of FR-001.
2. **Given** each case of the existing tests of this area, **When** the tests
   of the core run, **Then** a test of the core checks the same behaviour and
   passes.

---

### User Story 4 - As fast as the Electron build (Priority: P4)

The core does its part of the answer in less time than the Electron build
takes for the whole of it, so what the user waits for beyond the Electron
build's time is the messaging of spec 002, which is recorded beside it.

**Why this priority**: The input makes the time a measure of success.

**Independent Test**: Measure, in each build on the same machine, the time
from a view sending the lookup to its answer, for the three cases of the
input, and the core's own work for the same lookups, as SC-002 states.

**Acceptance Scenarios**:

1. **Given** the shell sync has ended, **When** the lookup of the default
   shell, of a shell set by name or of a shell set by path runs, **Then** the
   core's own work takes no longer than the Electron build's median from
   sending to answer, and both builds' medians are recorded with spec 002's
   round trip (Clarifications).

---

### User Story 5 - Terminals start from the environment of the user's shell (Priority: P5)

A maintainer porting the terminal of spec 005 asks the core for the
environment of a login shell of the shell a terminal starts, and gets the one
the Electron build gives its terminals, or the application's own with the
reason when the shell cannot give one.

**Why this priority**: Spec 005 waits for it (Clarifications), but no user of
the Tauri build sees it before spec 005 brings the terminals.

**Independent Test**: For zsh and bash, and fish where it is installed, whose
startup files set a variable and add a directory to `PATH`, and for a shell that does not exist,
one that exits with a failure and one that hangs, read the environment in
the core and in the Electron build for the same shell and settings, and
compare.

**Acceptance Scenarios**:

1. **Given** a shell whose startup files set a variable and add a directory
   to `PATH`, **When** the core reads its environment, **Then** it holds the
   variable and the `PATH` as that shell prints them, as in the Electron
   build.
2. **Given** no shell is named, **When** the core reads the environment,
   **Then** it is that of the terminal's shell at the time of the read.
3. **Given** a shell that cannot start, exits with a failure, prints no
   environment or runs past the time limit, **When** the core reads its
   environment, **Then** it gives the environment the shell sync left and the
   reason the Electron build gives, and a shell that ran past the time limit
   is stopped with its children.
4. **Given** the shell sync has not ended, **When** the core is asked for the
   environment, **Then** it waits for the shell sync first.

---

### Edge Cases

- A lookup arrives before the shell sync ends: the search path is not known
  yet. The core waits for the shell sync, at most its own time limit, then
  answers with the search path the shell sync leaves (FR-005).
- The shell sync failed: the search path is the application's own `PATH`, as
  in the Electron build.
- The text has spaces around it, a `~`, or a variable such as `$HOME`: it is
  taken as it is, with no trimming and no expansion, as in the Electron build.
  `" zsh"` is looked up as a name with a leading space, and `~/bin/fish` as a
  relative path.
- A relative path such as `bin/zsh`, or a search path entry such as `.`: it is
  resolved against the application's working directory, as in the Electron
  build. The two builds give the same answer when they run in the same working
  directory.
- The search path has empty entries, or the same directory twice: empty
  entries are skipped, and the first directory that holds the file wins.
- The file is a symbolic link to an executable file: it is found, and the
  answer names the link, not its target.
- The file exists but the user may not execute it, or it is executable but is
  a directory: it is not found.
- Two lookups are in flight at once: each is answered for its own text; which
  one the view shows is the view's concern (it keeps the latest).
- The shell setting changes after the window opened: every lookup reads the
  text it gets, the account and the files anew; nothing is cached between
  lookups.
- The account has no entry in the system's user database: the Electron build
  fails every lookup in that case, and the view shows no hint and no
  placeholder. The core answers as for an account without a login shell
  instead, as its shell sync of spec 009 already does. macOS creates no such
  account for a user who can log in.
- A cluster frame sends `look-up-terminal-shell`: no cluster frame sends it in
  either build, since only the preferences of the main window do. The core
  answers it as for the main window, as the Electron build does (FR-008).
- The shell setting changes between two reads of the environment of a login
  shell: each read uses the shell it is given, or the terminal's shell at the
  time of the read.
- The startup files print text around the environment, or wait for input: the
  text outside the marks of the shell sync is ignored, and the shell gets the
  same input as in the shell sync, so a shell waiting for more runs into the
  time limit.
- The environment of a login shell holds secrets, such as tokens the startup
  files export: neither it nor the shell's output is logged, as in the shell
  sync.

## Requirements _(mandatory)_

### Functional Requirements

#### The lookup

- **FR-001**: The core MUST answer `look-up-terminal-shell` with
  `{ shell, path? }`: `shell` the shell a terminal would start for the text,
  and `path` the file it would start, present only when there is one; the
  answer has no `path` member, not an empty or null one, when there is none.
- **FR-002**: The shell MUST be the text when it is not empty, and the user's
  default shell otherwise: the login shell of the account in the system's
  user database, else `SHELL`, else `PTYSHELL`, else `zsh`, of the core's own
  environment.
- **FR-003**: For a shell set by path, the path MUST be the shell as given,
  when it is a regular file, links followed, that the user may execute;
  otherwise there is none. The core MUST NOT normalize the path or resolve its
  links in the answer.
- **FR-004**: For a shell set by name, the path MUST be the first directory of
  the search path, in order, empty entries skipped, that holds a regular file
  of that name, links followed, that the user may execute, joined to the name
  as the Electron build joins them; otherwise there is none.
- **FR-005**: The search path MUST be the `PATH` of the environment the shell
  sync of spec 009 leaves: the login shell's entries followed by the core's
  own, or the core's own when the shell sync failed. A lookup that arrives
  before the shell sync ends MUST wait for it, no longer than the shell sync's
  own time limit.
- **FR-006**: The text MUST be used as it is, with no trimming and no expansion
  of `~` or variables. Every lookup MUST read the account, the environment and
  the files anew.
- **FR-007**: The lookup MUST NOT start the shell or any other process, and
  MUST NOT write a file; it reads only the type and the permissions of the
  files it considers.
- **FR-008**: The core MUST answer `look-up-terminal-shell` for every view, as
  the Electron build does, since the channels of the core stay open to every
  view (the clarifications of spec 004).

#### The environment of a login shell for the terminals

- **FR-009**: The core MUST give, for a given shell, or for the terminal's shell
  when none is given, the environment of a login shell of that shell: the
  shell started with the arguments, the input, the time limit and the parsing
  of the shell sync of spec 009, with the core's own environment and the
  `PATH` the shell sync leaves as its own and the three variables the shell
  sync adds reset afterwards, and
  given as the shell prints it, without the merge the shell sync applies to
  its own result. A shell that runs past the time limit MUST be stopped with
  its process group, as the shell sync stops it.
- **FR-010**: When the environment cannot be read, the core MUST give the
  environment the shell sync leaves, with the reason in the words of the
  shell sync's failures (`contracts/shell-sync.md` of spec 009), as the
  Electron build gives them.
- **FR-011**: The core MUST read the environment anew at each request, and a
  request that arrives before the shell sync ends MUST wait for it, no longer
  than its time limit. The environment and the shell's output MUST NOT be
  logged. Reusing an environment per shell is spec 005's (FR-008 of spec
  005).

#### The channels and the tests

- **FR-012**: Each channel of main-shell-env MUST be answered by the core, and
  its row in the channel list MUST say so.
- **FR-013**: The behaviour that the existing tests of this area check MUST
  hold in the core: each of their cases MUST have a test of the core that
  checks the same behaviour.

#### The Electron build

- **FR-014**: The Electron build MUST keep its behaviour, its files and its
  channels, and its extension API MUST NOT change (Principle III of the
  constitution).
- **FR-015**: The Electron build MUST keep building, and MUST pass its unit and
  integration tests (Principle VII). An existing test MUST NOT be removed or
  weakened to make it pass.

### Key Entities

- **The lookup request**: the text, a string, possibly empty; sent by any
  view, in practice the main window.
- **The lookup answer**: the shell a terminal would start, a string, never
  empty (FR-002 ends with `zsh`); and the path of the file it would start,
  absent when there is none.
- **The search path**: an ordered list of directories, from the environment
  the shell sync leaves.
- **The environment of a login shell**: the shell it is of, its variables, and
  the reason when they are the application's own because the shell's could
  not be read.

## Success Criteria _(mandatory)_

### Measurable Outcomes

- **SC-001**: On one machine and account, sending `look-up-terminal-shell`
  from a view of each build with the empty text, a shell on the search path
  by name, the same shell by path, a name the search path does not have, a
  file that cannot be executed, a directory and a path that does not exist
  gives equal answers in both builds, field by field.
- **SC-002**: For each of the default shell, a shell set by name and a shell
  set by path, the core's own work for a lookup, from the request reaching
  its channel to its answer, takes no longer than the Electron build's median
  time from a view sending the same request to its answer, on the same
  machine. Both builds' medians from sending to answer, over 20 lookups of
  each case in each of five runs sent from a view after the shell sync has
  ended, are recorded in `specs/baseline.md`, beside the round trip of a
  request of about 1 KB of spec 002, which the Tauri build's time includes.
- **SC-003**: A review of the section "main-shell-env" of the channel list
  finds, for each channel, the core named as its answerer and a test of the
  core that shows its answer.
- **SC-004**: Each case of the existing tests of this area has a test of the
  core that checks the same behaviour, and the tests of the core pass.
- **SC-005**: Looking up the path of an executable script that leaves a mark
  when it runs leaves no mark, and no file in the data directory changes
  during a lookup.
- **SC-006**: For zsh and bash, which macOS ships, and fish where it is
  installed, whose startup files set a variable and add a directory to `PATH`, and for a shell that does not exist, one that exits
  with a failure and one that hangs, the environment the core gives and its
  reason equal those the Electron build gives for the same shell, settings
  and machine, except variables that name the application itself or its
  process; and the shell that hangs has no process left once the time limit
  has passed.
- **SC-007**: With startup files that export a token, neither the token nor
  any other value of the environment of a login shell appears in the log.
- **SC-008**: The Electron build builds, and its unit and integration tests
  pass, with no existing test removed or weakened.

## Assumptions

- The behaviour to match is that of the Electron build's main side on macOS:
  `features/terminal-shell-lookup`, the macOS part of
  `main/shell-session/find-shell.ts` (`findUnixShellFile`), the default shell
  of `common/vars/main/default-shell.injectable.ts` and the login shell of
  `common/vars/main/user-info.injectable.ts`. What the Electron build does only
  on Windows, in the Snap or in the Flatpak package has no counterpart on
  macOS.
- The shell a terminal starts in the Electron build (`get-user-shell` of
  `main/kube-tools`) is chosen by the same rule as the lookup's shell, so the
  answer names the shell spec 005's terminals will start. The Electron build's
  shell sync falls back to the same default shell, `PTYSHELL` included, which
  `contracts/shell-sync.md` of spec 009 leaves out; the core's shell sync
  follows the Electron build here too (research R2 of the plan).
- In the Electron build, the shell sync runs while the application loads, and
  the main window opens only after it ends (`start-application.injectable.ts`
  of `packages/technical-features/application`), so every lookup sees the
  search path of FR-005. The core does not hold the
  window back for the shell sync (FR-033 of spec 009), so a lookup can arrive
  before it ends and waits for it (FR-005). The times of SC-002 are taken
  after the shell sync has ended, as a user opening the preferences meets
  them.
- The Tauri build has no preferences page of its own yet: the renderer's
  Terminal Shell Path section sends the lookup once the spec that runs the
  renderer brings it, without a change of the core. Until then the channel is
  checked by tests of the core and by sending it from a view, as spec 010
  checks its channels.
- The answer is the same text in both builds, so the view shows the same hint
  and placeholder; the hint's wording stays in the view.
- The environment of a login shell lives in `main/kube-tools` in the Electron
  build, which R9 of spec 001 gives to main-kube-tools, but spec 010 left it
  to main-shell-env and spec 005 (its Assumptions), and FR-008 of spec 005
  reads it from main-shell-env (Clarifications). Its other caller in the
  Electron build, `kube-tools-for-extensions`, has no counterpart, since the
  Tauri build has no extension system (Principle VII).
- The environment of a login shell has no caller in the Tauri build until
  spec 005 brings the terminals. It is checked by tests of the core and
  compared with the Electron build as SC-006 states. Reusing an environment
  per shell, and the terminal's own variables, are spec 005's.
- The shell sync and the environment of a login shell read a shell by the
  same rules. The shell sync merges its result into the application's
  environment; the environment of a login shell is given unmerged, as the
  Electron build gives it to its terminals. The shell starts with the
  application's own environment and the `PATH` the shell sync left, as the
  Electron build starts it with its first `process.env` object, whose `PATH`
  alone `setup-shell` changes before it replaces `process.env` with the
  merged environment; a read that fails gives the merged environment, which
  `compute-user-shell-environment` reads from the new `process.env`.
- The time limit of the shell sync applies to each read, as in the Electron
  build. The input sets no time for the environment of a login shell, so
  none is measured here; spec 005 measures what a terminal waits for.
- "The time to answer" is read as the time from the view sending the request
  to the view getting the answer; how it is observed is for the plan.
- Tests and measurements use files and directories made for them, and leave
  the user's own shell setting and startup files unchanged.
- Depends on the channels of `specs/002-messaging-for-tauri`,
  the views of `specs/004-cluster-frames`, the settings of
  `specs/007-main-foundation`, and the shell sync of
  `specs/009-main-cluster-connection`.
