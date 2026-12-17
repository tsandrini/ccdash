use super::*;

#[test]
fn a_junction_leads_to_its_target_and_goes_without_it() {
    let dir = std::env::temp_dir().join(format!("ccdash-junction-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (target, link) = (dir.join("target dir"), dir.join("link"));
    std::fs::create_dir_all(&target).unwrap();
    std::fs::write(target.join("file"), "through").unwrap();
    junction(&link, &target).unwrap();
    assert_eq!(
        std::fs::read_to_string(link.join("file")).unwrap(),
        "through"
    );
    assert_eq!(std::fs::read_link(&link).unwrap(), target);
    assert!(
        junction(&link, &target).is_err(),
        "the link is there already"
    );
    std::fs::remove_dir(&link).unwrap();
    assert!(target.join("file").exists(), "the target stays");
    assert!(junction(&link, std::path::Path::new(r"relative\dir")).is_err());
    assert!(!link.exists(), "a refused junction leaves nothing");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_user_registry_value_is_set_read_as_stored_and_removed() {
    let key = format!(r"Software\ccdash-test-{}", std::process::id());
    let long = format!(r"%USERPROFILE%\{}", "x".repeat(900));
    let read = || user_registry_string(&key, "path");
    assert_eq!(read().unwrap(), None);
    set_user_registry_string(&key, "path", &long, true).unwrap();
    assert_eq!(read().unwrap(), Some((long.clone(), true)));
    set_user_registry_string(&key, "path", "plain", false).unwrap();
    assert_eq!(read().unwrap(), Some(("plain".to_owned(), false)));
    // NOTE: a value of another kind is there: not "none", or a caller would write over it
    set_user_registry_number(&key, "path", 7).unwrap();
    assert!(read().is_err());
    delete_user_registry_value(&key, "path").unwrap();
    delete_user_registry_value(&key, "path").unwrap();
    assert_eq!(read().unwrap(), None);
    // NOTE: the key goes with the values it still holds, and is gone only once
    set_user_registry_string(&key, "other", "left", false).unwrap();
    delete_user_registry_key(&key).unwrap();
    assert_eq!(user_registry_string(&key, "other").unwrap(), None);
    delete_user_registry_key(&key).unwrap();
}

#[test]
fn processes_this_user_may_not_open_still_run() {
    // NOTE: the System process (4) refuses an unelevated user's SYNCHRONIZE
    assert!(pid_alive(4));
    assert!(!pid_alive(0), "the idle process is not one");
}

/// Set for the copy of this test binary that runs in a console of its own.
const CONSOLE_CHILD: &str = "CCDASH_TEST_CONSOLE_CHILD";

/// A console left as Claude Code leaves it when ended at once (raw VT
/// input, mouse tracking, the alternate screen) is restored by a process
/// that attaches to it. This binary runs again in a console of its own,
/// hidden, as the test's console must not be the one it breaks.
#[test]
fn a_console_left_raw_and_tracking_the_mouse_is_restored() {
    if std::env::var_os(CONSOLE_CHILD).is_some() {
        return restore_own_console();
    }
    use std::os::windows::process::CommandExt;
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "win::tests::a_console_left_raw_and_tracking_the_mouse_is_restored",
            "--nocapture",
        ])
        .env(CONSOLE_CHILD, "1")
        .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{said}");
    assert!(said.contains("1 passed"), "{said}");
}

/// A process tree ended with the value, a failed assertion's unwinding too.
struct Holder(std::process::Child);

impl Drop for Holder {
    fn drop(&mut self) {
        // NOTE: `cmd` and the `ping` under it; `procs::end_group` is the collector's
        let root = self.0.id();
        let below: Vec<u32> = processes()
            .into_iter()
            .filter(|process| process.ppid == root)
            .map(|process| process.pid)
            .collect();
        for pid in std::iter::once(root).chain(below) {
            let _ = terminate(pid);
        }
        let _ = self.0.wait();
    }
}

/// The processes attached to this process's console.
fn console_processes() -> Vec<u32> {
    let mut pids = [0u32; 16];
    // SAFETY: room for 16 pids, as given
    let count = unsafe { GetConsoleProcessList(pids.as_mut_ptr(), 16) } as usize;
    pids[..count.min(16)].to_vec()
}

fn restore_own_console() {
    // NOTE: a process to attach to, sharing this console and outliving its leaving
    let holder = Holder(
        std::process::Command::new("cmd")
            .args(["/c", "ping -n 30 127.0.0.1 >NUL"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap(),
    );
    // NOTE: a new process joins the console as it starts up; leaving first would end it
    let joined = (0..250).any(|_| {
        std::thread::sleep(Duration::from_millis(20));
        console_processes().contains(&holder.0.id())
    });
    assert!(joined, "the holder shares this console");
    let (input, output) = (
        open_console("CONIN$").unwrap(),
        open_console("CONOUT$").unwrap(),
    );
    // SAFETY: live console handles
    unsafe {
        SetConsoleMode(
            output.as_raw_handle(),
            ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING,
        );
        SetConsoleMode(input.as_raw_handle(), 0x208);
    }
    write_console(
        &output,
        "\x1b[?1000h\x1b[?1002h\x1b[?1003h\x1b[?1006h\x1b[?1049h",
    );
    // NOTE: one tracking mode at a time: 1003, set last, stands for 1000 and 1002 too
    let modes = |input: &OwnedHandle, output: &OwnedHandle| {
        [1003, 1006, 1049].map(|mode| dec_mode(input, output, mode))
    };
    assert_eq!(
        modes(&input, &output),
        [Some(1); 3],
        "set (DECRQM: 1 set, 2 reset)"
    );
    drop((input, output));
    let console = ForeignConsole::attach(holder.0.id()).expect("attached to the holder's console");
    console.restore().unwrap();
    let (input, output) = (
        open_console("CONIN$").unwrap(),
        open_console("CONOUT$").unwrap(),
    );
    let mut mode = 0;
    // SAFETY: a live console handle
    unsafe { GetConsoleMode(input.as_raw_handle(), &raw mut mode) };
    assert_eq!(mode, COOKED_INPUT, "{mode:#x}");
    // SAFETY: as above
    unsafe {
        SetConsoleMode(
            output.as_raw_handle(),
            ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING,
        )
    };
    assert_eq!(modes(&input, &output), [Some(2); 3], "reset");
    drop(console);
}

fn write_console(output: &OwnedHandle, text: &str) {
    let text: Vec<u16> = text.encode_utf16().collect();
    let mut written = 0;
    // SAFETY: `text` holds that many units
    let ok = unsafe {
        WriteConsoleW(
            output.as_raw_handle(),
            text.as_ptr(),
            text.len() as u32,
            &raw mut written,
            ptr::null(),
        )
    };
    assert_ne!(ok, 0, "{}", io::Error::last_os_error());
}

/// DEC private mode `mode` as the console answers DECRQM: 1 set, 2 reset.
fn dec_mode(input: &OwnedHandle, output: &OwnedHandle, mode: u32) -> Option<u32> {
    use windows_sys::Win32::System::Console::{INPUT_RECORD, KEY_EVENT, ReadConsoleInputW};
    write_console(output, &format!("\x1b[?{mode}$p"));
    let mut reply = String::new();
    while !reply.ends_with("$y") {
        // SAFETY: a live console handle
        if unsafe { WaitForSingleObject(input.as_raw_handle(), 2000) } != WAIT_OBJECT_0 {
            return None;
        }
        // SAFETY: all-zero is a valid INPUT_RECORD
        let mut record: INPUT_RECORD = unsafe { std::mem::zeroed() };
        let mut read = 0;
        // SAFETY: room for one record
        unsafe { ReadConsoleInputW(input.as_raw_handle(), &raw mut record, 1, &raw mut read) };
        // SAFETY: the union member EventType names
        if read == 1
            && u32::from(record.EventType) == KEY_EVENT
            && unsafe { record.Event.KeyEvent.bKeyDown } != 0
        {
            // SAFETY: as above
            reply.extend(char::from_u32(u32::from(unsafe {
                record.Event.KeyEvent.uChar.UnicodeChar
            })));
        }
    }
    reply
        .strip_prefix(&format!("\x1b[?{mode};"))?
        .strip_suffix("$y")?
        .parse()
        .ok()
}

fn ended(child: &ConsoleChild) -> u32 {
    loop {
        if let Some(code) = child.try_wait().unwrap() {
            return code;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn quotes_arguments_as_they_split() {
    let args = [
        "plain",
        "with space",
        r#"quo"te"#,
        r"trail\",
        r#"back\"q"#,
        "",
        r"C:\a b\",
    ]
    .map(String::from);
    let line = std::iter::once("prog".to_owned())
        .chain(args.iter().map(|a| quote_arg(a)))
        .collect::<Vec<_>>()
        .join(" ");
    assert_eq!(split_command_line(&line)[1..], args);
}

#[test]
fn programs_are_found_as_exe_or_batch_and_batch_files_run() {
    let dir = std::env::temp_dir().join(format!("ccdash-prog-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let shim = dir.join("ccdash-shim.cmd");
    std::fs::write(&shim, "@exit /b %~1\r\n").unwrap();
    let path_var = std::env::join_paths([dir.clone()]).unwrap();
    assert_eq!(find_in("ccdash-shim", &path_var), Some(shim.clone()));
    assert_eq!(find_in("ccdash-none", &path_var), None);
    assert!(find_program("cmd").is_some_and(|p| p.ends_with("cmd.exe")));
    let child = ConsoleChild::spawn_with(
        shim.to_str().unwrap(),
        &["7".into()],
        windows_sys::Win32::System::Threading::CREATE_NO_WINDOW,
    )
    .unwrap();
    assert_eq!(ended(&child), 7);
    // NOTE: std's Command runs a batch file it is given the path of
    let status = {
        use std::os::windows::process::CommandExt;
        std::process::Command::new(&shim)
            .arg("5")
            .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
            .status()
            .unwrap()
    };
    assert_eq!(status.code(), Some(5));
    assert!(batch_arguments(&shim, &["100%".into()]).is_err());
    assert_eq!(
        batch_arguments(&shim, &[r"C:\a b\".into()]).unwrap(),
        format!(r#"/d /e:ON /v:OFF /s /c ""{}" "C:\a b\\"""#, shim.display())
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_console_child_has_its_console_for_input() {
    let script = "exit ([int][Console]::IsInputRedirected + 7)";
    let args = ["-NoProfile", "-Command", script].map(String::from);
    // NOTE: CREATE_NO_WINDOW: a console of its own without a window on the desktop
    let child = ConsoleChild::spawn_with(
        "powershell",
        &args,
        windows_sys::Win32::System::Threading::CREATE_NO_WINDOW,
    )
    .unwrap();
    assert_eq!(ended(&child), 7, "stdin is the console, not redirected");
    assert!(ConsoleChild::spawn("ccdash-no-such-program", &[]).is_err());
}

#[test]
#[ignore = r"needs the C$ share over \\localhost"]
fn a_network_share_is_refused_at_once() {
    let local = std::env::temp_dir();
    let rest = local.to_str().unwrap().strip_prefix(r"C:\").unwrap();
    let unc = std::path::Path::new(r"\\localhost\C$").join(rest);
    // NOTE: a failed first read once left drop waiting for it forever
    let e = DirWatch::open(&unc).err().unwrap();
    assert_eq!(e.kind(), io::ErrorKind::Unsupported, "{e}");
}

#[test]
fn an_owner_only_directory_passes_it_on() {
    let dir = std::env::temp_dir().join(format!("ccdash-acl-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("before"), "x").unwrap();
    owner_only(&dir).unwrap();
    std::fs::write(dir.join("after"), "x").unwrap();
    let sid = user_sid().unwrap();
    let text = |name: &str| {
        let path: Vec<u16> = dir
            .join(name)
            .as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect();
        file_dacl_text(&path).unwrap()
    };
    // NOTE: read back, SDDL names a well-known account by its alias: a CI runner's
    // user is the built-in Administrator, `LA`
    let wanted = Descriptor::from_sddl(&format!("D:PAI(A;OICI;FA;;;{sid})"))
        .unwrap()
        .dacl_text()
        .unwrap();
    assert_eq!(
        text(""),
        wanted,
        "the user alone; a second call compares equal and leaves it"
    );
    let user = wanted
        .strip_prefix("D:PAI(A;OICI;FA;;;")
        .and_then(|rest| rest.strip_suffix(')'))
        .expect("one ACE, the user's");
    for file in ["before", "after"] {
        let acl = text(file);
        // NOTE: one inherited ACE, the user's
        assert_eq!(acl.matches("(A;").count(), 1, "{file}: {acl}");
        assert!(acl.ends_with(&format!(";;;{user})")), "{file}: {acl}");
    }
    owner_only(&dir).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_job_ends_and_counts_what_its_process_started() {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED};
    // NOTE: cmd starts ping and waits: a wrapper with a child, as git's is
    let mut child = std::process::Command::new("cmd")
        .args(["/c", "ping -n 30 127.0.0.1 >NUL"])
        .creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED)
        .spawn()
        .unwrap();
    let job = Job::adopt(child.as_raw_handle()).unwrap();
    let ping = (0..100)
        .find_map(|_| {
            std::thread::sleep(Duration::from_millis(20));
            processes()
                .into_iter()
                .find(|p| p.ppid == child.id() && p.exe.eq_ignore_ascii_case("ping.exe"))
        })
        .expect("ping under cmd");
    job.terminate();
    assert!(!child.wait().unwrap().success());
    let gone = (0..100).any(|_| {
        std::thread::sleep(Duration::from_millis(20));
        !pid_alive(ping.pid)
    });
    assert!(gone, "ping outlived the job");
    let used = job.usage();
    assert!(used.peak_kb > 0, "counted the processes of the job");
}

#[test]
fn this_process_is_listed_with_its_times_and_command_line() {
    let me = std::process::id();
    let listed = processes().into_iter().find(|p| p.pid == me).unwrap();
    assert!(
        listed.exe.to_ascii_lowercase().ends_with(".exe"),
        "{}",
        listed.exe
    );
    assert!(pid_alive(me) && pid_alive(listed.ppid));
    assert_eq!(parent_of(me), Some(listed.ppid));
    assert!(exe_name(me).is_some_and(|exe| exe.eq_ignore_ascii_case(&listed.exe)));
    let times = process_times(me).unwrap();
    let age_ms = crate::util::now_ms() - times.started_ms;
    assert!((0..600_000).contains(&age_ms), "{age_ms}");
    assert!(process_memory(me).unwrap() > 0);
    let args = split_command_line(&command_line(me).unwrap());
    let exe = std::env::current_exe().unwrap();
    let name = exe.file_stem().unwrap().to_string_lossy();
    assert!(args[0].contains(name.as_ref()), "{args:?}");
}

#[test]
fn this_machine_reports() {
    assert!(uptime_ms() > 0);
    assert!(slept_ms() >= 0);
    let (busy, total) = cpu_times().unwrap();
    assert!(busy <= total && total > 0);
    let memory = memory_status().unwrap();
    assert!(memory.avail <= memory.total && memory.total <= memory.commit_limit);
    let system = std::env::var("SystemDrive").unwrap() + "\\";
    assert!(disk_space(std::path::Path::new(&system)).unwrap().total > 0);
    let windows = std::path::Path::new(&system).join("Windows");
    assert_eq!(volume_of(&windows).as_deref(), Some(system.as_str()));
    assert!(adapters().is_ok());
    assert!(power_status().is_some());
    let (_, kernel) = os_version();
    assert!(kernel.starts_with("10.0."), "{kernel}");
}

#[test]
fn a_tree_watch_sees_files_and_directories() {
    let root = std::env::temp_dir().join(format!("ccdash-dirwatch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let mut watch = DirWatch::open(&root).unwrap();
    let writer = {
        let root = root.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            std::fs::create_dir(root.join("d")).unwrap();
            std::fs::write(root.join("d").join("f.txt"), "x").unwrap();
            std::fs::remove_dir_all(root.join("d")).unwrap();
        })
    };
    let mut seen = Vec::new();
    while !seen.contains(&(Change::Removed, "d".to_owned(), true)) {
        for e in watch.read().unwrap().unwrap_or_default() {
            seen.push((e.change, e.path, e.is_dir));
        }
    }
    writer.join().unwrap();
    assert!(
        seen.contains(&(Change::Added, "d".to_owned(), true)),
        "{seen:?}"
    );
    assert!(
        seen.contains(&(Change::Added, "d/f.txt".to_owned(), false)),
        "{seen:?}"
    );
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn command_lines_split_as_the_c_runtime_does() {
    assert_eq!(
        split_command_line(r#""C:\Program Files\x.exe" -c "a b" c"#),
        [r"C:\Program Files\x.exe", "-c", "a b", "c"]
    );
    assert!(split_command_line(" ").is_empty());
}

#[test]
fn a_child_ends_when_terminated() {
    let mut child = std::process::Command::new("cmd")
        .args(["/c", "ping -n 30 127.0.0.1 >nul"])
        .spawn()
        .unwrap();
    assert!(pid_alive(child.id()));
    terminate(child.id()).unwrap();
    assert!(!child.wait().unwrap().success());
    assert!(!pid_alive(child.id()));
}

#[test]
fn tells_objects_of_other_owners() {
    let system = std::env::var_os("SystemRoot").unwrap();
    // NOTE: TrustedInstaller owns the system's executables
    let notepad =
        std::fs::File::open(std::path::Path::new(&system).join(r"System32\notepad.exe")).unwrap();
    assert!(!owned_by_me(&notepad).unwrap());
}
