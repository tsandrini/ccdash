//! What of `util` is awaited, alone in its file. An `async fn` is compiled
//! where it is awaited, in the crates above: a line added above one would
//! have them compile it again, and in this file nothing is added above
//! them (`docs/development.md`, "Where a change lands in a file").

/// Resolves when the process is asked to end: SIGTERM or Ctrl-C; on
/// Windows Ctrl-C, Ctrl-Break or its console closing.
///
/// # Errors
///
/// A signal handler cannot be installed.
pub async fn shutdown() -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = signal(SignalKind::terminate())?;
        tokio::select! {
            _ = term.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
    }
    #[cfg(windows)]
    {
        use tokio::signal::windows::{ctrl_break, ctrl_close};
        let (mut brk, mut close) = (ctrl_break()?, ctrl_close()?);
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = brk.recv() => {}
            _ = close.recv() => {}
        }
    }
    Ok(())
}

/// Runs `command` to the end within `limit`, its output collected, stdin
/// closed; none when the time ran out. It is ended then, on Windows with
/// everything it started: in a job, since npm's `claude.cmd` is `cmd.exe`
/// starting `node.exe`, and ending `cmd.exe` alone leaves `node.exe`.
pub async fn output_within(
    command: &mut tokio::process::Command,
    limit: std::time::Duration,
) -> Option<std::io::Result<std::process::Output>> {
    answer_within(command, &[], limit).await
}

/// [`output_within`] for a command that is told something: `input` is
/// written to its stdin, which is closed after it. A command that ends
/// without reading all of it is no error.
pub async fn answer_within(
    command: &mut tokio::process::Command,
    input: &[u8],
    limit: std::time::Duration,
) -> Option<std::io::Result<std::process::Output>> {
    use std::process::Stdio;
    use tokio::io::AsyncWriteExt;
    command
        .stdin(if input.is_empty() {
            Stdio::null()
        } else {
            Stdio::piped()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    // NOTE: suspended until it is in its job; any creation flags set before are replaced
    #[cfg(windows)]
    command.creation_flags(windows_sys::Win32::System::Threading::CREATE_SUSPENDED);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) => return Some(Err(e)),
    };
    #[cfg(windows)]
    let job = child.raw_handle().and_then(|handle| {
        crate::win::Job::adopt(handle)
            .inspect_err(|e| tracing::debug!("a command outside a job: {e}"))
            .ok()
    });
    let stdin = child.stdin.take();
    // NOTE: written while the output is read: either pipe may fill first
    let told = async move {
        if let Some(mut stdin) = stdin {
            let _ = stdin.write_all(input).await;
        }
    };
    let output = tokio::time::timeout(limit, async {
        tokio::join!(told, child.wait_with_output()).1
    })
    .await
    .ok();
    #[cfg(windows)]
    if output.is_none()
        && let Some(job) = job
    {
        job.terminate();
    }
    output
}
