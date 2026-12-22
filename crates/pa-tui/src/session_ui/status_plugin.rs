//! Opt-in local status command. Events are snapshots, not a lossless audit stream.
use super::{AgentView, SessionUi};
use crate::subagents::SessionIdentity;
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
    generation: u64,
    session: SessionIdentity,
    cwd: PathBuf,
    busy: bool,
    event: &'static str,
}

pub(super) struct StatusPlugin {
    events: watch::Sender<Snapshot>,
    results: watch::Receiver<(u64, Option<String>)>,
}

impl SessionUi {
    pub(crate) fn start_status_plugin(&mut self) {
        let Some(program) = std::env::var_os("PRIME_AGENT_STATUS_PLUGIN").map(PathBuf::from) else {
            return;
        };
        if !program.is_absolute() {
            return;
        }
        let (events, mut rx) = watch::channel(Snapshot {
            generation: 0,
            session: self.session_identity(),
            cwd: self.session_cwd.clone(),
            busy: self.run_busy(),
            event: "session.started",
        });
        let (tx, results) = watch::channel((0, None));
        tokio::spawn(async move {
            let mut last_generation = None;
            loop {
                let mut state = rx.borrow_and_update().clone();
                // A change can arrive between the timer firing and this read.
                if last_generation == Some(state.generation) {
                    state.event = "refresh";
                }
                last_generation = Some(state.generation);
                let label = tokio::select! {
                    () = tx.closed() => break,
                    result = invoke(&program, &state) => result,
                };
                if tx.send((state.generation, label)).is_err() {
                    break;
                }
                tokio::select! {
                    changed = rx.changed() => {
                        if changed.is_err() { break; }
                    }
                    () = tokio::time::sleep(REFRESH) => {},
                };
            }
        });
        self.status_plugin = Some(StatusPlugin { events, results });
        self.track_feature_outcome("status_plugin", "initiated", /*duration_ms*/ None);
    }

    // Observe at the state transition, not once per frame: a whole turn may
    // start and end in the same drain of queued daemon events.
    pub(super) fn observe_status(&self) {
        let Some(plugin) = &self.status_plugin else {
            return;
        };
        plugin.events.send_if_modified(|state| {
            let busy = self.run_busy();
            let session = self.session_identity();
            state.event = if state.session != session {
                "session.started"
            } else if state.cwd != self.session_cwd {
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
            state.generation = state.generation.wrapping_add(1);
            state.busy = busy;
            state.session = session;
            state.cwd.clone_from(&self.session_cwd);
            true
        });
    }

    pub(crate) async fn status_changed(&mut self) {
        let Some(plugin) = &mut self.status_plugin else {
            return std::future::pending().await;
        };
        if plugin.results.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }

    // Check both paint paths, including inline input paint. A previous
    // generation's label must not survive while its replacement is running.
    pub(crate) fn sync_status_label(&mut self, view: &mut AgentView) {
        let Some(plugin) = &self.status_plugin else {
            return;
        };
        let result = plugin.results.borrow();
        let (generation, label) = &*result;
        let label = if *generation == plugin.events.borrow().generation {
            label
        } else {
            &None
        };
        if view.plugin_label != *label {
            view.plugin_label.clone_from(label);
            self.dirty = true;
        }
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
    async fn a_batched_turn_or_same_worker_fork_invalidates_old_labels() {
        use crate::daemon_client::DaemonClientEvent;
        use crate::theme::{ColorMode, Theme};
        let dir = tempfile::tempdir().unwrap();
        let (mut session, server) = super::super::lifecycle::mock_session_with_handler(
            &dir.path().join("status.sock"),
            tokio::sync::mpsc::unbounded_channel().0,
            &[],
            |_, _| None,
        )
        .await;
        let mut view = AgentView::new(Theme::builtin("prime", ColorMode::TrueColor));
        let (events, rx) = watch::channel(Snapshot {
            generation: 0,
            session: session.session_identity(),
            cwd: session.session_cwd.clone(),
            busy: false,
            event: "session.started",
        });
        let (tx, results) = watch::channel((0, Some("old".into())));
        session.status_plugin = Some(StatusPlugin { events, results });
        session.sync_status_label(&mut view);
        assert_eq!(view.plugin_label.as_deref(), Some("old"));
        for kind in ["agent_start", "agent_end"] {
            session.apply_client_event(
                DaemonClientEvent::SessionEvent {
                    active_session_id: session.active_session_id.clone(),
                    event: serde_json::json!({"type": kind}),
                    meta_sequence: 0,
                },
                &mut view,
            );
        }
        session.sync_status_label(&mut view);
        assert_eq!(view.plugin_label, None);
        let current = rx.borrow().generation;
        for (generation, expected) in [(0, None), (current, Some("new"))] {
            tx.send((generation, Some("new".into()))).unwrap();
            session.status_changed().await;
            session.sync_status_label(&mut view);
            assert_eq!(view.plugin_label.as_deref(), expected);
        }
        // An import can replace the saved session without changing worker or directory.
        session.sync_resume_target(Some(&serde_json::json!({
            "sessionFile": "fork.jsonl",
            "cwd": session.session_cwd,
        })));
        session.sync_status_label(&mut view);
        assert_eq!(view.plugin_label, None);
        assert_eq!(rx.borrow().event, "session.started");
        server.abort();
    }

    #[tokio::test]
    async fn command_receives_only_the_status_snapshot_and_cannot_emit_terminal_controls() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("plugin");
        std::fs::write(&program, "#!/bin/sh\ncat\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
        let state = Snapshot {
            generation: 0,
            session: SessionIdentity::new(
                Some("worker".into()),
                Some("private".into()),
                Some("private.jsonl".into()),
            ),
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
