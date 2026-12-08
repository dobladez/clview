# Spec-0022: implementation notes (2026-12-08)

Notes made while implementing [Spec-0022](0022-show-a-format-through-a-command-from-the-config.md): decisions, changes from its plan,
surprises, and what a later reader would want.

## The capped runner

- As planned, in `src/source/convert.rs`: `run` takes a `Job` (the arguments filled, the
  directory, stdin, `{out}`, the time and the cap), and `run_capped` is the trampoline that
  `main.rs` dispatches as `--run-capped`.
- **Files beyond the task's list:** `Cargo.toml` (the `convert` feature has to exist for the
  module's `cfg`, so it came with this task rather than the next) and `CONTRIBUTING.md` (its count
  of features, now thirteen).
- **The tests' trampoline.** The unit tests run in the test harness's binary, which can't be run
  again as `clv --run-capped`. Under `cfg(test)`, `started` spawns the program with
  `process_group(0)` instead, which gives the group that the trampoline's `setsid` gives. The
  session and the missing terminal are checked by hand here (below) and by an integration test in
  the next task, which runs the real binary.
- **A command's leftover child.** A child that holds the command's stdout after the command has
  exited (`sh -c 'sleep 100 & echo early'`) holds the run until its time, which then kills the
  group. The run ends when the command has exited *and* its stdout is closed.
- **The kill.** `Group::kill` sends `SIGKILL` to the group, then to the process: before the
  trampoline's `setsid` the group doesn't exist, and the process alone is killed. Both come before
  the command is reaped, so its id can't be another process's yet.
- **The stderr said** is its first 1 KiB, each line trimmed, empty lines left out, joined by `; `,
  control characters made U+FFFD, and the result cut at 1 KiB again (the joins can lengthen it; the
  test caught that).
- **A program not found** is checked before the spawn: a name on `PATH`'s absolute directories, or a
  path. The trampoline's own `exec` failure is said too, on stderr, if the check passes and the exec
  fails.
- Checked by hand under script(1): `clv --run-capped sh -c 'ps -o pid=,pgid=,tty= -p $$; : < /dev/tty'`
  printed the shell's own pid as its group, `??` as its terminal, and `/dev/tty: Device not
  configured`.
- **Seen failing**, each fix reverted and copied back (`cmp`):
  - the group kill (only the process killed, and no `process_group(0)`):
    `a_command_past_its_time_is_killed_with_its_group` (a `sleep 4712` left) and
    `a_command_past_its_output_is_killed`;
  - the cap on stdout and `{out}`: `a_command_past_its_output_is_killed` (stopped at its time instead);
    the cap on `{out}` alone, the same test at the `{out}` case;
  - control characters kept: `a_failure_is_said_with_its_stderr_made_printable`;
  - no wait for a free place: `at_most_four_commands_run_at_once`;
  - `{{` not read: `a_placeholder_stands_anywhere_in_an_argument_and_two_braces_are_one`;
  - mode 0755: `a_private_directory_is_its_own_and_goes_with_what_is_in_it`.
