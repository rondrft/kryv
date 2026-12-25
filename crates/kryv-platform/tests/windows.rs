#![cfg(windows)]
#![allow(clippy::unwrap_used, missing_docs)]

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::Path;
use std::process::Command;

use kryv_platform::{create_private, delete_secret, is_remote, load_secret, store_secret};

#[test]
fn private_files_grant_access_to_the_user_and_the_system_only() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("secret é.env");
    let mut file = create_private(&path).unwrap();
    file.write_all(b"KEY=fake").unwrap();
    drop(file);
    assert_eq!(fs::read(&path).unwrap(), b"KEY=fake");
    assert_eq!(
        create_private(&path).unwrap_err().kind(),
        ErrorKind::AlreadyExists
    );

    let script = "$acl = Get-Acl -LiteralPath $env:TARGET; \
        $me = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value; \
        $acl.AreAccessRulesProtected; \
        $acl.GetAccessRules($true, $true, [Security.Principal.SecurityIdentifier]) | \
        ForEach-Object { $_.IdentityReference.Value.Replace($me, 'me') } | Sort-Object";
    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("TARGET", &path)
        .env_remove("PSModulePath")
        .output()
        .unwrap();
    let output = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<_> = output.lines().map(str::trim).collect();
    assert_eq!(lines, ["True", "me", "S-1-5-18"]);
}

#[test]
fn network_folders_are_recognized() {
    for path in [r"\\server\share\x", r"\\?\UNC\server\share"] {
        assert!(is_remote(Path::new(path)), "{path}");
    }
    let here = std::env::temp_dir();
    for path in [
        here.as_path(),
        Path::new(r"C:\"),
        Path::new("x"),
        Path::new(""),
    ] {
        assert!(!is_remote(path), "{path:?}");
    }
}

#[test]
fn secrets_are_stored_replaced_and_forgotten() {
    let name = format!("Kryv/test/{}", std::process::id());
    assert!(load_secret(&name).unwrap().is_none());
    store_secret(&name, b"first").unwrap();
    store_secret(&name, b"second").unwrap();
    assert_eq!(load_secret(&name).unwrap().unwrap().as_slice(), b"second");
    delete_secret(&name).unwrap();
    assert!(load_secret(&name).unwrap().is_none());
    delete_secret(&name).unwrap();
}

#[test]
fn names_with_an_embedded_nul_are_rejected() {
    assert_eq!(
        store_secret("a\0b", b"x").unwrap_err().kind(),
        ErrorKind::InvalidInput
    );
}

#[cfg(feature = "window")]
#[test]
fn a_change_in_a_registry_key_is_noticed() {
    use std::sync::mpsc;
    use std::time::Duration;

    let path = format!(r"Software\KryvTest-{}", std::process::id());
    let reg = |arguments: &[&str]| {
        let key = format!(r"HKCU\{path}");
        let mut command = Command::new("reg.exe");
        command.arg(arguments[0]).arg(key).args(&arguments[1..]);
        assert!(command.output().unwrap().status.success());
    };
    assert!(kryv_platform::watch_user_key(&path, || {}).is_err());

    reg(&["add", "/f"]);
    let (sender, receiver) = mpsc::channel();
    let watched = path.clone();
    std::thread::spawn(move || {
        kryv_platform::watch_user_key(&watched, || sender.send(()).unwrap_or_default())
    });
    let mut changes = 0;
    for value in 0..20 {
        reg(&["add", "/v", "Light", "/d", &value.to_string(), "/f"]);
        changes += usize::from(receiver.recv_timeout(Duration::from_millis(500)).is_ok());
    }
    reg(&["delete", "/f"]);
    // The first ones can come before the thread starts to watch.
    assert!(changes >= 10, "{changes}");
}

#[cfg(feature = "window")]
#[test]
fn a_signal_reaches_its_receiver_and_nobody_else_can_send_it() {
    use std::thread;
    use std::time::Duration;

    use kryv_platform::{Signal, send_signal};

    let name = format!("KryvTest-{}", std::process::id());
    assert!(send_signal(&name, Duration::ZERO).unwrap());

    let signal = Signal::receive(&name).unwrap();
    let taken = Signal::receive(&name).err().unwrap();
    assert_eq!(taken.kind(), ErrorKind::AlreadyExists);

    let script = "$name = \"Local\\$env:TARGET\"; \
        $rights = [Security.AccessControl.EventWaitHandleRights]::ReadPermissions; \
        $event = [Threading.EventWaitHandle]::OpenExisting($name, $rights); \
        $acl = $event.GetAccessControl(); \
        $me = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value; \
        $acl.AreAccessRulesProtected; \
        $acl.GetAccessRules($true, $true, [Security.Principal.SecurityIdentifier]) | \
        ForEach-Object { $_.IdentityReference.Value.Replace($me, 'me') } | Sort-Object";
    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("TARGET", &name)
        .env_remove("PSModulePath")
        .output()
        .unwrap();
    let output = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<_> = output.lines().map(str::trim).collect();
    assert_eq!(lines, ["True", "me", "S-1-5-18"]);

    assert!(!send_signal(&name, Duration::ZERO).unwrap());
    signal.wait().unwrap();
    let receiver = thread::spawn(move || signal.wait());
    assert!(send_signal(&name, Duration::from_secs(10)).unwrap());
    receiver.join().unwrap().unwrap();

    for other_namespace in [r"Global\KryvTest", ""] {
        let error = Signal::receive(other_namespace).err().unwrap();
        assert_eq!(error.kind(), ErrorKind::InvalidInput);
    }
}

#[test]
fn crash_reports_leave_the_heap_out() {
    use windows_sys::Win32::System::ErrorReporting::{
        WER_FAULT_REPORTING_FLAG_NOHEAP, WerGetFlags,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    kryv_platform::keep_heap_out_of_crash_reports().unwrap();
    let mut flags = 0;
    // SAFETY: the call takes no arguments and returns a handle that needs no closing.
    let process = unsafe { GetCurrentProcess() };
    // SAFETY: the handle is that of this process and the flags are written once.
    let result = unsafe { WerGetFlags(process, &mut flags) };
    assert_eq!(result, 0);
    assert_ne!(flags & WER_FAULT_REPORTING_FLAG_NOHEAP, 0);
}

#[test]
fn files_that_others_can_open_are_told_apart() {
    let dir = tempfile::tempdir().unwrap();
    let private = dir.path().join("private");
    kryv_platform::create_private(&private).unwrap();
    assert!(kryv_platform::is_private(&private).unwrap());
    let grant = |right: &str| {
        let output = Command::new("icacls.exe")
            .arg(&private)
            .args(["/grant", right])
            .output()
            .unwrap();
        assert!(output.status.success());
    };
    grant("*S-1-5-32-544:F");
    assert!(kryv_platform::is_private(&private).unwrap());
    grant("*S-1-5-32-545:R");
    assert!(!kryv_platform::is_private(&private).unwrap());
    assert!(kryv_platform::is_private(&dir.path().join("missing")).is_err());
}

#[cfg(feature = "window")]
#[test]
fn a_window_leaves_the_captures_and_comes_back() {
    use kryv_platform::hide_from_capture;
    use raw_window_handle::{RawWindowHandle, Win32WindowHandle, WindowHandle};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
        WS_OVERLAPPEDWINDOW,
    };

    let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
    let none = std::ptr::null_mut();
    // SAFETY: the class is of the system and ends in zero, and nothing else is passed. It is never shown.
    let window = unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            9,
            9,
            none,
            none,
            none,
            none,
        )
    };
    let raw = RawWindowHandle::Win32(Win32WindowHandle::new(
        (window as isize).try_into().unwrap(),
    ));
    // SAFETY: the window lives until the end of this test.
    let handle = unsafe { WindowHandle::borrow_raw(raw) };
    let affinity = || {
        let mut value = 0;
        // SAFETY: the window is open, and the number outlives the call.
        assert_ne!(unsafe { GetWindowDisplayAffinity(window, &mut value) }, 0);
        value
    };
    hide_from_capture(handle, true).unwrap();
    assert_eq!(affinity(), WDA_EXCLUDEFROMCAPTURE);
    hide_from_capture(handle, false).unwrap();
    assert_eq!(affinity(), WDA_NONE);
    // SAFETY: this thread created it, and nothing uses it after this.
    unsafe { DestroyWindow(window) };
}
