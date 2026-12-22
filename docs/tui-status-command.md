# TUI status command

Show a local clock, build result or other short label in the Prime Agent footer without changing the agent or daemon. The interactive TUI runs a fresh executable in the background for each update. This keeps rendering independent of the command, but costs a process launch per update. Keep the command cheap and read cached results rather than starting expensive work.

## Why separate status plugins from lifecycle hooks?

[PR #3857](https://github.com/PrimeIntellect-ai/prime-agent/pull/3857) proposed a configurable status line. This prototype keeps the fixed position below the editor but uses a single executable instead of a shell string. The TUI owns truncation and the adjacent `/speed` readout. A command supplies content without taking over layout or loading code into the client process.

[PR #3642](https://github.com/PrimeIntellect-ai/prime-agent/pull/3642) proposed bounded lifecycle hooks with capabilities such as adding context or denying tool calls. A status plugin needs neither. Its input is a snapshot, not an authorization request. If an update is skipped or fails, only the label is affected. Multiple attached clients can each run the plugin, so it must not be used for once-only side effects.

A possible next step is a plugin manifest declaring event subscriptions and output destinations. Keep display updates local to the client. A hook that changes context or blocks a tool would instead need to run at the authoritative session boundary, with explicit trust, a deadline and a defined failure policy. This prototype implements neither manifests nor blocking hooks.

## Try a UTC clock

Save this as `$HOME/prime-status` on a Unix system with Python 3 on `/usr/bin:/bin`. If Python lives elsewhere, use its absolute path in the first line.

```python
#!/usr/bin/env python3
import json
import sys
import time

state = json.load(sys.stdin)
activity = "busy" if state["busy"] else "idle"
print(time.strftime("%H:%M:%S UTC", time.gmtime()), activity)
```

```sh
chmod 700 "$HOME/prime-status"
PRIME_AGENT_STATUS_PLUGIN="$HOME/prime-status" prime-agent
```

The variable takes one absolute executable path, not a shell command or argument list. Relative paths are ignored. Launch without the variable to disable the label.

## Protocol (version 1)

Read one JSON object from standard input through EOF. Do not wait for a newline.

```json
{"version":1,"event":"session.started","cwd":"/home/user/project","busy":false}
```

`cwd` is the active session directory, not the Python kernel's current directory. `busy` reflects the TUI's current run state. `event` describes what triggered the snapshot:

- `session.started`: initial snapshot or switch to another session, including an existing one.
- `cwd.changed`: the session directory changed.
- `turn.started` or `turn.completed`: the session became busy or idle. Completion does not imply success.
- `refresh`: about two seconds after the previous invocation finishes if nothing changes.

Updates run serially and rapid changes can coalesce. A session, directory or busy-state change clears the old label before the next paint. Results from before the change are discarded even if the state has since changed back. A periodic refresh never replaces a pending change event. Each idle client can launch approximately 1,800 short-lived processes per hour at the two-second refresh interval. Compute the label from the current snapshot; do not count events or use them as an audit log.

Write one plain UTF-8 label to standard output and exit successfully within one second. The limit is 4,096 bytes including whitespace. The TUI trims surrounding whitespace and rejects remaining control characters, including ANSI escapes. Empty, invalid or oversized output, launch failures, timeouts and nonzero exits leave no custom label. Standard error is discarded. Long labels are shortened to fit; the speed indicator appears alongside the label only when space permits.

## Security

Use a trusted executable in a directory you control. The TUI launches it directly from the executable's parent directory with the environment cleared except for `PATH=/usr/bin:/bin`. The snapshot excludes prompts, transcripts and session IDs, but does disclose the session path. Treat that path as data, never as shell code. The command runs with your permissions, not in a sandbox. Avoid printing secrets or launching background processes. On timeout only the direct child is targeted for termination. Descendants can outlive it and open output pipes can delay completion.

## Manual checks

1. Start with the example above. The clock should advance while idle. Start a long turn and check that `idle` changes to `busy` and back.
2. Narrow the terminal and check that the label fits on one row. Widen it again to see the full label.
3. Replace the example's `print` line with `time.sleep(5)`. The label should disappear after a timeout, and typing should remain responsive. Restore the line and check that the clock returns on refresh.
4. Restart without `PRIME_AGENT_STATUS_PLUGIN` and check that the normal footer returns.
