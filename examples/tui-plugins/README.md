# Experimental TUI extensions

This branch builds on the [status command proposal](../../docs/tui-status-command.md). It adds a Git label and a native activity sidebar that also displays the label. Here `cwd` follows the Python kernel when available, unlike the session-only directory in the proposal. The sidebar reads activity locally; the executable never receives the roster or tool calls.

Build from the checkout root with `cargo build --locked --release -p pa-cli --bin prime-agent`. Start the interactive client with a trusted executable (Unix):

```sh
PRIME_AGENT_STATUS_PLUGIN="$PWD/examples/tui-plugins/git-footer.py" target/release/prime-agent
```

The command is optional. The example uses Python 3 and reads Git metadata, including linked worktrees and detached HEAD. Its yellow label shares a row with `/speed`. Run it directly to inspect the protocol:

```sh
printf '{"version":1,"event":"session.started","cwd":"/tmp","busy":false}' | examples/tui-plugins/git-footer.py
```

## Local command contract (v1)

Set `PRIME_AGENT_STATUS_PLUGIN` to an absolute executable path, without arguments or shell syntax. Only use code you trust: this is not a sandbox. The command runs as your user with its own directory as the working directory and a minimal PATH (`/usr/bin:/bin`). Do not enable a program from an untrusted checkout. The UI does not discover plugins from repositories.

Each invocation receives one JSON object on stdin, terminated by EOF. The fields are `version`, `event`, `cwd` (the last reported Python kernel directory, initially the session directory) and `busy`. No prompt, tool payload, session ID or transcript is sent. Events are `session.started` (including attachment), `cwd.changed`, `turn.started`, `turn.completed` (busy/idle transitions) and `refresh` after two seconds without a change. Snapshots can coalesce. They are not hooks that can block, change or audit agent actions.

Write one plain UTF-8 line to stdout. The client clears the label on empty or invalid output, a nonzero exit, more than 4096 bytes, or a one-second timeout. The command should not start background processes. The worker is separate from the render loop and disabled in headless mode.

## Built-in activity sidebar

Use `/sottoagenti` (**F2**) for **Sottoagenti** or `/sottoagenti chiamate` (**F3**) for **Chiamate**. Repeating a command keeps its tab open. Press the active key again to close. The right pane takes 44 columns and hides below 105 columns or while an overlay owns the screen. This is a local, read-only view, not a second output channel for the external command. It uses data already available to the terminal client. It cannot inspect private child transcripts or submit prompts.
