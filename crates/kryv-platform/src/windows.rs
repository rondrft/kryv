use std::ffi::{OsStr, OsString, c_void};
use std::fs::File;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Component, Path, PathBuf, Prefix};
use std::ptr;

use windows_sys::Win32::Foundation::{
    ERROR_NOT_FOUND, GENERIC_WRITE, INVALID_HANDLE_VALUE, LocalFree,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
    GetNamedSecurityInfoW, SDDL_REVISION_1, SE_FILE_OBJECT,
};
use windows_sys::Win32::Security::Credentials::{
    CRED_PERSIST_SESSION, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW,
    CredWriteW,
};
use windows_sys::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, DACL_SECURITY_INFORMATION, GetAce, GetTokenInformation,
    INHERIT_ONLY_ACE, PSID, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::{
    CREATE_NEW, CreateFileW, FILE_ATTRIBUTE_NORMAL, GetDriveTypeW,
};
use windows_sys::Win32::System::Console::{
    CONSOLE_SCREEN_BUFFER_INFO, CTRL_BREAK_EVENT, CTRL_C_EVENT, GetConsoleScreenBufferInfo,
    GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE, SetConsoleCtrlHandler,
};
use windows_sys::Win32::System::ErrorReporting::{WER_FAULT_REPORTING_FLAG_NOHEAP, WerSetFlags};
use windows_sys::Win32::System::LibraryLoader::{
    LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories,
};
use windows_sys::Win32::System::SystemServices::{ACCESS_ALLOWED_ACE_TYPE, ACCESS_DENIED_ACE_TYPE};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows_sys::Win32::System::WindowsProgramming::DRIVE_REMOTE;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MessageBoxW, SW_SHOWNORMAL,
};
use windows_sys::core::BOOL;
use zeroize::{Zeroize, Zeroizing};

pub(crate) fn create_private(path: &Path) -> io::Result<File> {
    // Set on creation, so the file is never readable by others.
    let access = PrivateAccess::new("FA")?;
    let attributes = access.attributes();
    let path = wide(long_path(path)?.as_os_str())?;
    // SAFETY: `path` is NUL-terminated, and it and `attributes` outlive the call.
    let handle = unsafe {
        CreateFileW(
            path.as_ptr(),
            GENERIC_WRITE,
            0,
            &attributes,
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL,
            ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the handle was just opened and nothing else owns it.
    Ok(unsafe { File::from_raw_handle(handle) })
}

pub(crate) fn create_private_folder(path: &Path) -> io::Result<()> {
    std::fs::create_dir_all(path)
}

/// Permissions for the system and the current user only.
pub(crate) struct PrivateAccess(Local);

impl PrivateAccess {
    /// Grants `rights`, in the notation of security descriptors.
    pub(crate) fn new(rights: &str) -> io::Result<Self> {
        let user = current_user_sid()?;
        // Protected, so nothing is inherited.
        let sddl = format!("D:P(A;;{rights};;;SY)(A;;{rights};;;{user})");
        let sddl = wide(OsStr::new(&sddl))?;
        let mut descriptor = Local(ptr::null_mut());
        // SAFETY: `sddl` is NUL-terminated and outlives the call, and the out pointer is valid.
        check(unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor.0,
                ptr::null_mut(),
            )
        })?;
        Ok(Self(descriptor))
    }

    /// The result points to `self`, which has to outlive its use.
    pub(crate) fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.0.0,
            bInheritHandle: 0,
        }
    }
}

pub(crate) fn is_private(path: &Path) -> io::Result<bool> {
    /// The system, the administrators, who can open anything anyway, and the owner.
    const TRUSTED: [&str; 3] = ["S-1-5-18", "S-1-5-32-544", "S-1-3-4"];
    let name = wide(long_path(path)?.as_os_str())?;
    let mut list: *mut ACL = ptr::null_mut();
    let mut descriptor = Local(ptr::null_mut());
    // SAFETY: `name` is NUL-terminated and every out pointer points to a local. The list points
    // into the descriptor, which lives until the end of the function.
    let code = unsafe {
        GetNamedSecurityInfoW(
            name.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            ptr::null_mut(),
            ptr::null_mut(),
            &mut list,
            ptr::null_mut(),
            &mut descriptor.0,
        )
    };
    if code != 0 {
        return Err(io::Error::from_raw_os_error(code as i32));
    }
    if list.is_null() {
        // Without a list, everybody has access.
        return Ok(false);
    }
    let user = current_user_sid()?;
    // SAFETY: the list is not null and belongs to the descriptor.
    let count = unsafe { (*list).AceCount };
    for at in 0..u32::from(count) {
        let mut entry = ptr::null_mut();
        // SAFETY: the list is valid and the out pointer points to a local.
        check(unsafe { GetAce(list, at, &mut entry) })?;
        // SAFETY: every entry starts with a header.
        let header = unsafe { *entry.cast::<ACE_HEADER>() };
        let kind = u32::from(header.AceType);
        let is_denied = kind == ACCESS_DENIED_ACE_TYPE;
        if is_denied || u32::from(header.AceFlags) & INHERIT_ONLY_ACE != 0 {
            continue;
        }
        if kind != ACCESS_ALLOWED_ACE_TYPE {
            // Rare kinds, which Kryv never creates.
            return Ok(false);
        }
        // SAFETY: an entry of this type is an ACCESS_ALLOWED_ACE, whose last field starts the SID.
        let sid = unsafe { &raw mut (*entry.cast::<ACCESS_ALLOWED_ACE>()).SidStart };
        // SAFETY: the SID is inside the entry, which Windows validated with the list.
        let sid = unsafe { sid_text(sid.cast()) }?;
        if sid != user && !TRUSTED.contains(&sid.as_str()) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn current_user_sid() -> io::Result<String> {
    let mut token = ptr::null_mut();
    // SAFETY: returns a constant pseudo-handle and has no preconditions.
    let process = unsafe { GetCurrentProcess() };
    // SAFETY: `process` is valid and the out pointer points to a local.
    check(unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) })?;
    // SAFETY: the handle was just opened and nothing else owns it.
    let token = unsafe { OwnedHandle::from_raw_handle(token) };

    // TOKEN_USER holds a pointer, so the buffer has to be aligned like one. It is followed by
    // the SID, which takes at most 68 bytes.
    let mut buffer = [0usize; 32];
    let mut written = 0;
    // SAFETY: the buffer is writable and its real size is given.
    check(unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            buffer.as_mut_ptr().cast(),
            size_of_val(&buffer) as u32,
            &mut written,
        )
    })?;
    // SAFETY: the call above succeeded, so the buffer starts with an initialized TOKEN_USER.
    let user = unsafe { &*buffer.as_ptr().cast::<TOKEN_USER>() };
    // SAFETY: the SID points into `buffer`, which is still alive.
    unsafe { sid_text(user.User.Sid) }
}

/// # Safety
///
/// `sid` must point to a valid SID.
unsafe fn sid_text(sid: PSID) -> io::Result<String> {
    let mut text = ptr::null_mut();
    // SAFETY: the caller guarantees that the SID is valid, and the out pointer points to a local.
    check(unsafe { ConvertSidToStringSidW(sid, &mut text) })?;
    let text = Local(text.cast());

    let mut sid = String::new();
    for at in 0.. {
        let unit = text.0.cast::<u16>().wrapping_add(at);
        // SAFETY: the string is NUL-terminated and the loop stops at the terminator.
        let unit = unsafe { *unit };
        match u8::try_from(unit) {
            Ok(0) => break,
            Ok(byte) => sid.push(char::from(byte)),
            Err(_) => return Err(io::ErrorKind::InvalidData.into()),
        }
    }
    Ok(sid)
}

pub(crate) fn is_remote(path: &Path) -> bool {
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return false;
    };
    match prefix.kind() {
        Prefix::UNC(..) | Prefix::VerbatimUNC(..) => true,
        Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
            let root = [u16::from(letter), u16::from(b':'), u16::from(b'\\'), 0];
            // SAFETY: the text ends in zero and outlives the call.
            unsafe { GetDriveTypeW(root.as_ptr()) == DRIVE_REMOTE }
        }
        _ => false,
    }
}

pub(crate) fn system_version() -> String {
    let version = windows_version::OsVersion::current();
    let (major, minor, build) = (version.major, version.minor, version.build);
    format!("Windows {major}.{minor}.{build}")
}

pub(crate) fn computer_name() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_default()
}

pub(crate) fn store_secret(name: &str, secret: &[u8]) -> io::Result<()> {
    let mut name = wide(OsStr::new(name))?;
    // The API takes a mutable pointer; a copy avoids casting away the const.
    let mut secret = Zeroizing::new(secret.to_vec());
    let credential = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: name.as_mut_ptr(),
        CredentialBlobSize: u32::try_from(secret.len()).map_err(|_| io::ErrorKind::InvalidInput)?,
        CredentialBlob: secret.as_mut_ptr(),
        Persist: CRED_PERSIST_SESSION,
        ..Default::default()
    };
    // SAFETY: every pointer in `credential` is null or refers to a live local.
    check(unsafe { CredWriteW(&credential, 0) })
}

pub(crate) fn load_secret(name: &str) -> io::Result<Option<Zeroizing<Vec<u8>>>> {
    let name = wide(OsStr::new(name))?;
    let mut credential = ptr::null_mut();
    // SAFETY: `name` is NUL-terminated and the out pointer points to a local.
    let read = unsafe { CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut credential) };
    if let Err(error) = check(read) {
        return if is_not_found(&error) {
            Ok(None)
        } else {
            Err(error)
        };
    }
    // SAFETY: the call succeeded, so this is a valid credential until it is freed.
    let fields = unsafe { &*credential };
    let secret = if fields.CredentialBlobSize == 0 {
        Zeroizing::default()
    } else {
        let len = fields.CredentialBlobSize as usize;
        // SAFETY: the blob is a writable allocation of this size that nothing else refers to.
        let blob = unsafe { std::slice::from_raw_parts_mut(fields.CredentialBlob, len) };
        let secret = Zeroizing::new(blob.to_vec());
        blob.zeroize();
        secret
    };
    // SAFETY: allocated by CredReadW, freed once and not used afterwards.
    unsafe { CredFree(credential.cast()) };
    Ok(Some(secret))
}

pub(crate) fn delete_secret(name: &str) -> io::Result<()> {
    let name = wide(OsStr::new(name))?;
    // SAFETY: `name` is NUL-terminated and outlives the call.
    match check(unsafe { CredDeleteW(name.as_ptr(), CRED_TYPE_GENERIC, 0) }) {
        Err(error) if is_not_found(&error) => Ok(()),
        result => result,
    }
}

pub(crate) fn protect(purpose: &str, secret: &[u8]) -> io::Result<Vec<u8>> {
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: the inputs outlive the call, which does not write to them, and the output is a local.
    check(unsafe {
        CryptProtectData(
            &blob(secret)?,
            ptr::null(),
            &blob(purpose.as_bytes())?,
            ptr::null(),
            ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    })?;
    // SAFETY: the call succeeded, so the output is an allocation of this function.
    Ok(unsafe { take(output) }.to_vec())
}

pub(crate) fn unprotect(purpose: &str, protected: &[u8]) -> io::Result<Zeroizing<Vec<u8>>> {
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: the inputs outlive the call, which does not write to them, and the output is a local.
    check(unsafe {
        CryptUnprotectData(
            &blob(protected)?,
            ptr::null_mut(),
            &blob(purpose.as_bytes())?,
            ptr::null(),
            ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    })?;
    // SAFETY: the call succeeded, so the output is an allocation of this function.
    Ok(unsafe { take(output) })
}

/// The API takes mutable pointers, but documents that it only reads the inputs.
fn blob(bytes: &[u8]) -> io::Result<CRYPT_INTEGER_BLOB> {
    Ok(CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(bytes.len()).map_err(|_| io::ErrorKind::InvalidInput)?,
        pbData: bytes.as_ptr().cast_mut(),
    })
}

/// Copies what the data protection API returned, erases it and frees it.
///
/// # Safety
///
/// `output` has to come from a call that succeeded, and not be used afterwards.
unsafe fn take(output: CRYPT_INTEGER_BLOB) -> Zeroizing<Vec<u8>> {
    let memory = Local(output.pbData.cast());
    if memory.0.is_null() || output.cbData == 0 {
        return Zeroizing::default();
    }
    // SAFETY: the caller guarantees that this is an allocation of this size that nothing else uses.
    let bytes = unsafe { std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize) };
    let copy = Zeroizing::new(bytes.to_vec());
    bytes.zeroize();
    copy
}

pub(crate) fn open_in_browser(url: &str) -> io::Result<()> {
    let verb = wide(OsStr::new("open"))?;
    let url = wide(OsStr::new(url))?;
    // SAFETY: both texts are NUL-terminated and outlive the call, and the rest may be null.
    let result = unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            verb.as_ptr(),
            url.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // Not a real handle: up to 32 it is an error code.
    if result as usize <= 32 {
        return Err(io::Error::from_raw_os_error(result as i32));
    }
    Ok(())
}

pub(crate) fn show_error(title: &str, text: &str) {
    let (Ok(title), Ok(text)) = (wide(OsStr::new(title)), wide(OsStr::new(text))) else {
        return;
    };
    let style = MB_OK | MB_ICONERROR | MB_SETFOREGROUND;
    // SAFETY: both texts are NUL-terminated and outlive the call, and there is no owner window.
    unsafe { MessageBoxW(ptr::null_mut(), text.as_ptr(), title.as_ptr(), style) };
}

pub(crate) fn terminal_width(output: crate::Output) -> Option<usize> {
    let name = match output {
        crate::Output::Standard => STD_OUTPUT_HANDLE,
        crate::Output::Error => STD_ERROR_HANDLE,
    };
    // SAFETY: takes a constant. The handle belongs to the process and is not closed here.
    let handle = unsafe { GetStdHandle(name) };
    let mut info = CONSOLE_SCREEN_BUFFER_INFO::default();
    // SAFETY: the structure outlives the call, which fails with anything that is not a console.
    if unsafe { GetConsoleScreenBufferInfo(handle, &mut info) } == 0 {
        return None;
    }
    // What is seen: the buffer of the classic console can be wider than its window.
    let window = info.srWindow;
    usize::try_from(i32::from(window.Right) - i32::from(window.Left) + 1).ok()
}

pub(crate) fn leave_ctrl_c_to_children() -> io::Result<()> {
    // A handler rather than the "ignore" flag, because children would inherit the flag.
    // SAFETY: the handler is a static function that only looks at its argument.
    check(unsafe { SetConsoleCtrlHandler(Some(swallow_ctrl_c), 1) })
}

pub(crate) fn restrict_dll_search() -> io::Result<()> {
    // SAFETY: the call takes only flags.
    check(unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) })
}

pub(crate) fn keep_heap_out_of_crash_reports() -> io::Result<()> {
    // SAFETY: the call takes only flags.
    let result = unsafe { WerSetFlags(WER_FAULT_REPORTING_FLAG_NOHEAP) };
    if result != 0 {
        return Err(io::Error::from_raw_os_error(result));
    }
    Ok(())
}

extern "system" fn swallow_ctrl_c(event: u32) -> BOOL {
    BOOL::from(matches!(event, CTRL_C_EVENT | CTRL_BREAK_EVENT))
}

/// Memory that Windows allocated with `LocalAlloc`.
struct Local(*mut c_void);

impl Drop for Local {
    fn drop(&mut self) {
        // SAFETY: the pointer is null, which is allowed, or came from the API and is freed once.
        unsafe { LocalFree(self.0) };
    }
}

pub(crate) fn check(result: BOOL) -> io::Result<()> {
    if result == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn is_not_found(error: &io::Error) -> bool {
    error.raw_os_error() == Some(ERROR_NOT_FOUND as i32)
}

/// The form of a path that is not limited to 260 characters, which the standard library also uses
/// but does not expose.
fn long_path(path: &Path) -> io::Result<PathBuf> {
    let full = std::path::absolute(path)?;
    let text = full.as_os_str().to_string_lossy();
    if text.starts_with(r"\\?\") || text.contains('\u{fffd}') {
        return Ok(full);
    }
    let long = OsString::from(match text.strip_prefix(r"\\") {
        Some(share) => format!(r"\\?\UNC\{share}"),
        None => format!(r"\\?\{text}"),
    });
    Ok(long.into())
}

pub(crate) fn wide(text: &OsStr) -> io::Result<Vec<u16>> {
    let mut units: Vec<u16> = text.encode_wide().collect();
    if units.contains(&0) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    units.push(0);
    Ok(units)
}
