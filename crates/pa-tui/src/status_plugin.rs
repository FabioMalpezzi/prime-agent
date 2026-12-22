//! Opt-in local status command. Events are snapshots, not a lossless audit stream.
use crate::session_ui::SessionUi;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::watch;

const MAX_BYTES: u64 = 4096;
const REFRESH: Duration = Duration::from_secs(2);
const DEADLINE: Duration = Duration::from_secs(1);

#[derive(Clone)]
struct Snapshot {
    session: String,
    cwd: PathBuf,
    busy: bool,
    event: &'static str,
}

pub(crate) struct StatusPlugin {
    events: watch::Sender<Snapshot>,
    results: watch::Receiver<Option<(Snapshot, Option<String>)>>,
}

impl StatusPlugin {
    pub(crate) fn start(session: &SessionUi) -> Option<Self> {
        let program = PathBuf::from(std::env::var_os("PRIME_AGENT_STATUS_PLUGIN")?);
        if !program.is_absolute() {
            return None;
        }
        let (events, mut rx) = watch::channel(Snapshot {
            session: session.active_session_id.clone(),
            cwd: session.worktree_cwd.clone(),
            busy: session.run_busy(),
            event: "session.started",
        });
        let (tx, results) = watch::channel(None);
        tokio::spawn(async move {
            let mut refresh = false;
            loop {
                let mut state = rx.borrow_and_update().clone();
                if refresh {
                    state.event = "refresh";
                }
                let label = tokio::select! {
                    () = tx.closed() => break,
                    result = invoke(&program, &state) => result,
                };
                if tx.send(Some((state, label))).is_err() {
                    break;
                }
                refresh = tokio::select! {
                    changed = rx.changed() => {
                        if changed.is_err() { break; }
                        false
                    }
                    () = tokio::time::sleep(REFRESH) => true,
                };
            }
        });
        Some(Self { events, results })
    }

    pub(crate) fn observe(&self, session: &SessionUi) -> bool {
        let mut clear = false;
        self.events.send_if_modified(|state| {
            let busy = session.run_busy();
            state.event = if state.session != session.active_session_id {
                clear = true;
                "session.started"
            } else if state.cwd != session.worktree_cwd {
                clear = true;
                "cwd.changed"
            } else if state.busy != busy {
                if busy {
                    "turn.started"
                } else {
                    "turn.completed"
                }
            } else {
                return false;
            };
            state.busy = busy;
            state.session.clone_from(&session.active_session_id);
            state.cwd.clone_from(&session.worktree_cwd);
            true
        });
        clear
    }

    pub(crate) async fn next(&mut self) -> Option<String> {
        while self.results.changed().await.is_ok() {
            if let Some((state, label)) = self.results.borrow_and_update().as_ref() {
                let current = self.events.borrow();
                if state.session == current.session
                    && state.cwd == current.cwd
                    && state.busy == current.busy
                {
                    return label.clone();
                }
            }
        }
        std::future::pending().await
    }
}

async fn invoke(program: &Path, state: &Snapshot) -> Option<String> {
    tokio::time::timeout(DEADLINE, async {
        let data =
            serde_json::json!({"version":1,"event":state.event,"cwd":state.cwd,"busy":state.busy});
        let mut child = tokio::process::Command::new(program)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .current_dir(program.parent()?)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .ok()?;
        let mut input = child.stdin.take()?;
        input.write_all(data.to_string().as_bytes()).await.ok()?;
        drop(input);
        let mut text = String::new();
        let size = child
            .stdout
            .take()?
            .take(MAX_BYTES + 1)
            .read_to_string(&mut text)
            .await
            .ok()?;
        if size as u64 > MAX_BYTES || !child.wait().await.ok()?.success() {
            return None;
        }
        let label = text.trim();
        (!label.is_empty() && !label.chars().any(char::is_control)).then(|| label.to_owned())
    })
    .await
    .ok()
    .flatten()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[tokio::test]
    async fn command_receives_only_the_status_snapshot_and_cannot_emit_terminal_controls() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("plugin");
        std::fs::write(&program, "#!/bin/sh\ncat\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
        let state = Snapshot {
            session: "private".into(),
            cwd: dir.path().to_owned(),
            busy: true,
            event: "turn.started",
        };
        let reply = invoke(&program, &state).await.unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&reply).unwrap(),
            serde_json::json!({"version":1,"event":"turn.started","cwd":dir.path(),"busy":true})
        );
        std::fs::write(&program, "#!/bin/sh\ncat >/dev/null\nprintf '\\033[2J'\n").unwrap();
        assert_eq!(invoke(&program, &state).await, None);
    }
}
