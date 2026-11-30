//! Windows containment: an AppContainer with no capabilities and a job object, applied at
//! process creation, verified while the worker is still suspended (M9, F04).
//!
//! This is the one module of the workspace allowed `unsafe` (owner decision, 29 Nov 2026):
//! the standard library has no interface to AppContainers, job objects, process thread
//! attributes or token queries, and no maintained safe crate covers them together, so it
//! calls Microsoft's own bindings (`windows-sys`). Every handle, SID, ACL and attribute list
//! is owned by a guard that releases it on every path ([`Handle`], [`Sid`], [`Local`],
//! [`Attributes`]); every return value is checked; nothing outside this module sees a raw
//! handle. The rest of the program uses [`crate::spawn`], [`crate::contain_self`] and
//! [`Process`].
//!
//! References: Microsoft Learn, "Implementing an AppContainer", "Job Objects",
//! "UpdateProcThreadAttribute" (PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, _HANDLE_LIST,
//! _JOB_LIST, _CHILD_PROCESS_POLICY, _ALL_APPLICATION_PACKAGES_POLICY).

use crate::{Exit, Limits, Options, Process as Public, Spawned};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::time::Duration;
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HANDLE_FLAG_INHERIT, LocalFree,
    SetHandleInformation, WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::Authorization::{
    EXPLICIT_ACCESS_W, GRANT_ACCESS, GetNamedSecurityInfoW, SE_FILE_OBJECT, SetEntriesInAclW, SetNamedSecurityInfoW,
    TRUSTEE_IS_SID, TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
};
use windows_sys::Win32::Security::Isolation::{CreateAppContainerProfile, DeriveAppContainerSidFromAppContainerName};
use windows_sys::Win32::Security::{
    ACL, AccessCheck, CreateWellKnownSid, DACL_SECURITY_INFORMATION, DuplicateToken, FreeSid, GENERIC_MAPPING,
    GetTokenInformation, InitializeSecurityDescriptor, IsValidSid, NO_INHERITANCE, PRIVILEGE_SET, PSECURITY_DESCRIPTOR,
    PSID, SECURITY_ATTRIBUTES, SECURITY_CAPABILITIES, SECURITY_DESCRIPTOR, SECURITY_MAX_SID_SIZE,
    SecurityIdentification, SetSecurityDescriptorDacl, SetSecurityDescriptorGroup, SetSecurityDescriptorOwner,
    TOKEN_APPCONTAINER_INFORMATION, TOKEN_DUPLICATE, TOKEN_GROUPS, TOKEN_INFORMATION_CLASS, TOKEN_PRIMARY_GROUP,
    TOKEN_QUERY, TOKEN_USER, TokenAppContainerSid, TokenCapabilities, TokenIsAppContainer, TokenPrimaryGroup,
    TokenUser, WinBuiltinAnyPackageSid,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
    JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_LIMIT_JOB_MEMORY, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOB_OBJECT_LIMIT_PROCESS_MEMORY, JOB_OBJECT_LIMIT_PROCESS_TIME, JOB_OBJECT_UILIMIT_DESKTOP,
    JOB_OBJECT_UILIMIT_DISPLAYSETTINGS, JOB_OBJECT_UILIMIT_EXITWINDOWS, JOB_OBJECT_UILIMIT_GLOBALATOMS,
    JOB_OBJECT_UILIMIT_HANDLES, JOB_OBJECT_UILIMIT_READCLIPBOARD, JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS,
    JOB_OBJECT_UILIMIT_WRITECLIPBOARD, JOBOBJECT_BASIC_UI_RESTRICTIONS, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectBasicUIRestrictions, JobObjectExtendedLimitInformation, QueryInformationJobObject,
    SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DETACHED_PROCESS, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess, GetExitCodeProcess, InitializeProcThreadAttributeList,
    LPPROC_THREAD_ATTRIBUTE_LIST, OpenProcessToken, PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY,
    PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST,
    PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, PROCESS_INFORMATION, ResumeThread, STARTF_USESTDHANDLES,
    STARTUPINFOEXW, TerminateProcess, WaitForSingleObject,
};

/// `PROCESS_CREATION_ALL_APPLICATION_PACKAGES_OPT_OUT` and
/// `PROCESS_CREATION_CHILD_PROCESS_RESTRICTED` (winbase.h; in windows-sys's
/// WindowsProgramming module, not otherwise needed).
const ALL_APPLICATION_PACKAGES_OPT_OUT: u32 = 1;
const CHILD_PROCESS_RESTRICTED: u32 = 1;

/// `SECURITY_DESCRIPTOR_REVISION` (winnt.h; 1 in all Windows versions).
const SECURITY_DESCRIPTOR_REVISION: u32 = 1;

/// Read-only object-specific right for `AccessCheck` LPAC discrimination: avoids
/// Medium-integrity `NO_WRITE_UP` denial and avoids implicit owner `READ_CONTROL`/`WRITE_DAC`.
const PROBE_READ_ACCESS: u32 = 0x0001;
const PROBE_GENERIC_MAPPING: GENERIC_MAPPING = GENERIC_MAPPING {
    GenericRead: PROBE_READ_ACCESS,
    GenericWrite: 0x0002,
    GenericExecute: 0x0004,
    GenericAll: 0x0007,
};

/// The variables a contained worker gets: locations of the system and of the user profile
/// (which Windows redirects into the AppContainer's own folders), nothing else.
const ENVIRONMENT: [&str; 12] = [
    "SystemRoot",
    "SystemDrive",
    "windir",
    "ALLUSERSPROFILE",
    "ProgramData",
    "PUBLIC",
    "USERPROFILE",
    "HOMEDRIVE",
    "HOMEPATH",
    "LOCALAPPDATA",
    "APPDATA",
    "TEMP",
];

static SETUP: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The AppContainer profile the worker runs in (created once per user, no administrator
/// rights needed, no capabilities).
const PROFILE: &str = "ElectricStudio.TableWorker";

fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain(std::iter::once(0)).collect()
}

fn last_error(what: &str) -> String {
    // SAFETY: GetLastError reads the calling thread's last-error value; no arguments.
    let code = unsafe { GetLastError() };
    format!("{what} failed (Windows error {code})")
}

/// An owned kernel handle, closed on drop.
struct Handle(HANDLE);

impl Handle {
    fn new(h: HANDLE, what: &str) -> Result<Handle, String> {
        if h.is_null() || h as isize == -1 { Err(last_error(what)) } else { Ok(Handle(h)) }
    }
    /// Give the handle to the standard library (which then closes it).
    fn into_owned(self) -> OwnedHandle {
        let h = self.0;
        std::mem::forget(self);
        // SAFETY: `h` is a valid, open handle this guard owned exclusively; ownership moves to
        // the OwnedHandle, which closes it exactly once.
        unsafe { OwnedHandle::from_raw_handle(h) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is open and owned only by this guard; closed exactly once.
        unsafe { CloseHandle(self.0) };
    }
}

// SAFETY: kernel handles may be used and closed from any thread.
unsafe impl Send for Handle {}

/// A SID allocated by the AppContainer API, freed with FreeSid.
struct Sid(PSID);

impl Drop for Sid {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the SID was returned by CreateAppContainerProfile or
            // DeriveAppContainerSidFromAppContainerName, which document FreeSid as its release.
            unsafe { FreeSid(self.0) };
        }
    }
}

/// Memory the security API allocated with LocalAlloc.
struct Local(*mut core::ffi::c_void);

impl Drop for Local {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: allocated by GetNamedSecurityInfoW or SetEntriesInAclW, released once.
            unsafe { LocalFree(self.0) };
        }
    }
}

fn container_sid() -> Result<Sid, String> {
    let name = wide(PROFILE);
    let display = wide("Electric Studio workbook worker");
    let description = wide("Parses untrusted Excel workbooks with no capabilities");
    let mut sid: PSID = null_mut();
    // SAFETY: the strings are NUL-terminated and outlive the call; no capabilities are passed
    // (null, 0); `sid` receives a SID this function then owns.
    let hr = unsafe {
        CreateAppContainerProfile(name.as_ptr(), display.as_ptr(), description.as_ptr(), null(), 0, &mut sid)
    };
    if hr >= 0 {
        return Ok(Sid(sid));
    }
    let exists = (0x8007_0000u32 | ERROR_ALREADY_EXISTS) as i32;
    if hr != exists {
        return Err(format!("CreateAppContainerProfile failed (0x{:08x})", hr as u32));
    }
    // SAFETY: as above; derives the existing profile's SID.
    let hr = unsafe { DeriveAppContainerSidFromAppContainerName(name.as_ptr(), &mut sid) };
    if hr >= 0 {
        Ok(Sid(sid))
    } else {
        Err(format!("DeriveAppContainerSidFromAppContainerName failed (0x{:08x})", hr as u32))
    }
}

/// Grant the AppContainer read and execute on the worker's program file, so it can be
/// started from a folder that doesn't already allow app containers (a build folder).
/// Best effort: an installed program is already readable; creation fails closed if not.
fn grant_program(program: &Path, sid: &Sid) {
    let path = wide(program);
    let mut dacl: *mut ACL = null_mut();
    let mut sd: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: `path` is NUL-terminated; `dacl` points into `sd`, which this function owns
    // (released by the Local guard below).
    let r = unsafe {
        GetNamedSecurityInfoW(
            path.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            &mut dacl,
            null_mut(),
            &mut sd,
        )
    };
    let _sd = Local(sd);
    if r != 0 {
        return;
    }
    let access = EXPLICIT_ACCESS_W {
        grfAccessPermissions: windows_sys::Win32::Foundation::GENERIC_READ
            | windows_sys::Win32::Foundation::GENERIC_EXECUTE,
        grfAccessMode: GRANT_ACCESS,
        grfInheritance: NO_INHERITANCE,
        Trustee: TRUSTEE_W {
            pMultipleTrustee: null_mut(),
            MultipleTrusteeOperation: 0,
            TrusteeForm: TRUSTEE_IS_SID,
            TrusteeType: TRUSTEE_IS_UNKNOWN,
            ptstrName: sid.0.cast(),
        },
    };
    let mut new: *mut ACL = null_mut();
    // SAFETY: one entry naming a valid SID; the old DACL is valid while `_sd` lives; `new` is
    // allocated by the call and released by the guard below.
    let r = unsafe { SetEntriesInAclW(1, &access, dacl, &mut new) };
    let _new = Local(new.cast());
    if r != 0 {
        return;
    }
    // SAFETY: `path` is NUL-terminated, `new` a valid ACL; only the DACL is set.
    unsafe {
        SetNamedSecurityInfoW(
            path.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            new,
            null(),
        )
    };
}

/// A process-thread attribute list, deleted on drop. The values it points to must outlive it
/// (they are borrowed by `spawn` for the whole creation).
struct Attributes {
    buffer: Vec<usize>,
}

impl Attributes {
    fn new(count: u32) -> Result<Attributes, String> {
        let mut size = 0usize;
        // SAFETY: a size query: a null list and a valid out-pointer (fails by design with
        // ERROR_INSUFFICIENT_BUFFER, filling `size`).
        unsafe { InitializeProcThreadAttributeList(null_mut(), count, 0, &mut size) };
        if size == 0 {
            return Err(last_error("InitializeProcThreadAttributeList (size)"));
        }
        let mut buffer = vec![0usize; size.div_ceil(std::mem::size_of::<usize>())];
        // SAFETY: `buffer` is at least `size` bytes, pointer-aligned, and lives as long as the
        // returned guard, which deletes the list before freeing it.
        let ok = unsafe { InitializeProcThreadAttributeList(buffer.as_mut_ptr().cast(), count, 0, &mut size) };
        if ok == 0 {
            return Err(last_error("InitializeProcThreadAttributeList"));
        }
        Ok(Attributes { buffer })
    }

    fn list(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.buffer.as_mut_ptr().cast()
    }

    /// Set `attribute` to `value` (borrowed: it must live until the process is created).
    fn set<T>(&mut self, attribute: u32, value: &T, size: usize) -> Result<(), String> {
        let list = self.list();
        // SAFETY: the list was initialised for enough attributes; `value` points to `size`
        // readable bytes that outlive the creation (the caller keeps them in scope).
        let ok = unsafe {
            windows_sys::Win32::System::Threading::UpdateProcThreadAttribute(
                list,
                0,
                attribute as usize,
                (value as *const T).cast(),
                size,
                null_mut(),
                null(),
            )
        };
        if ok == 0 { Err(last_error("UpdateProcThreadAttribute")) } else { Ok(()) }
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        let list = self.list();
        // SAFETY: the list was initialised by InitializeProcThreadAttributeList.
        unsafe { DeleteProcThreadAttributeList(list) };
    }
}

fn job(limits: &Limits) -> Result<Handle, String> {
    // SAFETY: an unnamed job with default security; the handle is owned by the guard.
    let job = Handle::new(unsafe { CreateJobObjectW(null(), null()) }, "CreateJobObjectW")?;
    // SAFETY: a zeroed limits structure is a valid "no limits" value.
    let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
    info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
        | JOB_OBJECT_LIMIT_PROCESS_MEMORY
        | JOB_OBJECT_LIMIT_JOB_MEMORY
        | JOB_OBJECT_LIMIT_PROCESS_TIME
        | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
    info.BasicLimitInformation.ActiveProcessLimit = 1;
    // In 100-nanosecond units.
    info.BasicLimitInformation.PerProcessUserTimeLimit = (limits.cpu.as_millis() as i64) * 10_000;
    info.ProcessMemoryLimit = limits.memory as usize;
    info.JobMemoryLimit = limits.memory as usize;
    // SAFETY: `info` is a valid structure of the size passed, read during the call only.
    let ok = unsafe {
        SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    };
    if ok == 0 {
        return Err(last_error("SetInformationJobObject (limits)"));
    }
    let ui = JOBOBJECT_BASIC_UI_RESTRICTIONS {
        UIRestrictionsClass: JOB_OBJECT_UILIMIT_DESKTOP
            | JOB_OBJECT_UILIMIT_DISPLAYSETTINGS
            | JOB_OBJECT_UILIMIT_EXITWINDOWS
            | JOB_OBJECT_UILIMIT_GLOBALATOMS
            | JOB_OBJECT_UILIMIT_HANDLES
            | JOB_OBJECT_UILIMIT_READCLIPBOARD
            | JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS
            | JOB_OBJECT_UILIMIT_WRITECLIPBOARD,
    };
    // SAFETY: as above.
    let ok = unsafe {
        SetInformationJobObject(
            job.0,
            JobObjectBasicUIRestrictions,
            (&ui as *const JOBOBJECT_BASIC_UI_RESTRICTIONS).cast(),
            std::mem::size_of::<JOBOBJECT_BASIC_UI_RESTRICTIONS>() as u32,
        )
    };
    if ok == 0 {
        return Err(last_error("SetInformationJobObject (UI)"));
    }
    Ok(job)
}

/// An anonymous pipe: (the child's end, inheritable; the parent's end, not inheritable).
fn pipe(child_reads: bool) -> Result<(Handle, Handle), String> {
    let sa = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: null_mut(),
        bInheritHandle: 1,
    };
    let (mut read, mut write): (HANDLE, HANDLE) = (null_mut(), null_mut());
    // SAFETY: valid out-pointers and attributes; both handles are owned by guards at once.
    let ok = unsafe { CreatePipe(&mut read, &mut write, &sa, 0) };
    if ok == 0 {
        return Err(last_error("CreatePipe"));
    }
    let (read, write) = (Handle(read), Handle(write));
    let (child, parent) = if child_reads { (read, write) } else { (write, read) };
    // SAFETY: `parent.0` is an open handle; only its inherit flag is cleared.
    let ok = unsafe { SetHandleInformation(parent.0, HANDLE_FLAG_INHERIT, 0) };
    if ok == 0 {
        return Err(last_error("SetHandleInformation"));
    }
    Ok((child, parent))
}

/// Quote one command-line argument the way the C runtime parses it.
fn quote(arg: &str, out: &mut String) {
    if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
        out.push_str(arg);
        return;
    }
    out.push('"');
    let mut backslashes = 0;
    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            c => {
                out.extend(std::iter::repeat_n('\\', backslashes));
                out.push(c);
                backslashes = 0;
            }
        }
    }
    out.extend(std::iter::repeat_n('\\', backslashes * 2));
    out.push('"');
}

fn system_directory() -> Result<Vec<u16>, String> {
    let mut buf = vec![0u16; 520];
    // SAFETY: the buffer holds `buf.len()` UTF-16 units.
    let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n == 0 || n >= buf.len() {
        return Err(last_error("GetSystemDirectoryW"));
    }
    buf.truncate(n);
    buf.push(0);
    Ok(buf)
}

fn query_token_buffer(
    token: HANDLE,
    class: TOKEN_INFORMATION_CLASS,
    min_size: usize,
    what: &str,
) -> Result<Vec<usize>, String> {
    let mut len = 0u32;
    // SAFETY: a size query (null buffer, length 0) fills `len` with the required byte count.
    unsafe { GetTokenInformation(token, class, null_mut(), 0, &mut len) };
    if (len as usize) < min_size {
        return Err(last_error(what));
    }
    let mut buf = vec![0usize; (len as usize).div_ceil(std::mem::size_of::<usize>())];
    // SAFETY: `buf` holds at least `len` bytes, pointer-aligned for the token info struct.
    let ok = unsafe { GetTokenInformation(token, class, buf.as_mut_ptr().cast(), len, &mut len) };
    if ok == 0 || (len as usize) < min_size {
        return Err(last_error(what));
    }
    Ok(buf)
}

fn require_valid_sid(sid: PSID, what: &str) -> Result<PSID, String> {
    if sid.is_null() {
        return Err(format!("{what} returned a null SID"));
    }
    // SAFETY: `sid` is non-null and points into a buffer kept alive by the caller.
    let valid = unsafe { IsValidSid(sid) };
    if valid == 0 {
        return Err(format!("{what} returned an invalid SID"));
    }
    Ok(sid)
}

fn access_check_sids(imp_token: HANDLE, owner: PSID, group: PSID, grant_sids: &[PSID]) -> Result<bool, String> {
    let entries: Vec<EXPLICIT_ACCESS_W> = grant_sids
        .iter()
        .map(|&sid| EXPLICIT_ACCESS_W {
            grfAccessPermissions: PROBE_READ_ACCESS,
            grfAccessMode: GRANT_ACCESS,
            grfInheritance: NO_INHERITANCE,
            Trustee: TRUSTEE_W {
                pMultipleTrustee: null_mut(),
                MultipleTrusteeOperation: 0,
                TrusteeForm: TRUSTEE_IS_SID,
                TrusteeType: TRUSTEE_IS_UNKNOWN,
                ptstrName: sid.cast(),
            },
        })
        .collect();
    let mut dacl: *mut ACL = null_mut();
    // SAFETY: `entries` has `entries.len()` valid `EXPLICIT_ACCESS_W` items referencing live SIDs;
    // `dacl` is allocated by `SetEntriesInAclW` and released by the `Local` guard below.
    let r = unsafe { SetEntriesInAclW(entries.len() as u32, entries.as_ptr(), null(), &mut dacl) };
    let _dacl_guard = Local(dacl.cast());
    if r != 0 || dacl.is_null() {
        return Err(format!("SetEntriesInAclW failed (Windows error {r})"));
    }
    // SAFETY: a zeroed `SECURITY_DESCRIPTOR` is valid storage before `InitializeSecurityDescriptor`.
    let mut sd: SECURITY_DESCRIPTOR = unsafe { std::mem::zeroed() };
    // SAFETY: `sd` is valid, aligned storage for an absolute security descriptor.
    let ok = unsafe {
        InitializeSecurityDescriptor((&mut sd as *mut SECURITY_DESCRIPTOR).cast(), SECURITY_DESCRIPTOR_REVISION)
    };
    if ok == 0 {
        return Err(last_error("InitializeSecurityDescriptor"));
    }
    // SAFETY: `sd` is initialized and `owner` is a valid SID that outlives `sd`.
    let ok = unsafe { SetSecurityDescriptorOwner((&mut sd as *mut SECURITY_DESCRIPTOR).cast(), owner, 0) };
    if ok == 0 {
        return Err(last_error("SetSecurityDescriptorOwner"));
    }
    // SAFETY: `sd` is initialized and `group` is a valid SID that outlives `sd`.
    let ok = unsafe { SetSecurityDescriptorGroup((&mut sd as *mut SECURITY_DESCRIPTOR).cast(), group, 0) };
    if ok == 0 {
        return Err(last_error("SetSecurityDescriptorGroup"));
    }
    // SAFETY: `sd` is initialized and `dacl` is a valid ACL owned by `_dacl_guard` for this call.
    let ok = unsafe { SetSecurityDescriptorDacl((&mut sd as *mut SECURITY_DESCRIPTOR).cast(), 1, dacl, 0) };
    if ok == 0 {
        return Err(last_error("SetSecurityDescriptorDacl"));
    }
    // SAFETY: a zeroed `PRIVILEGE_SET` is valid output storage for `AccessCheck`.
    let mut priv_set: PRIVILEGE_SET = unsafe { std::mem::zeroed() };
    let mut priv_len = std::mem::size_of::<PRIVILEGE_SET>() as u32;
    let mut granted = 0u32;
    let mut access_status = 0i32;
    // SAFETY: `sd` has owner, group and DACL set; `imp_token` is an impersonation token; output
    // buffers are valid and sized for the call.
    let ok = unsafe {
        AccessCheck(
            (&mut sd as *mut SECURITY_DESCRIPTOR).cast(),
            imp_token,
            PROBE_READ_ACCESS,
            &PROBE_GENERIC_MAPPING,
            &mut priv_set,
            &mut priv_len,
            &mut granted,
            &mut access_status,
        )
    };
    if ok == 0 {
        return Err(last_error("AccessCheck"));
    }
    if access_status != 0 {
        if (granted & PROBE_READ_ACCESS) != PROBE_READ_ACCESS {
            return Err(format!("AccessCheck granted unexpected mask 0x{granted:x}"));
        }
        return Ok(true);
    }
    // SAFETY: `GetLastError` reads the calling thread's last-error value set by `AccessCheck`.
    let err = unsafe { GetLastError() };
    if err == ERROR_ACCESS_DENIED {
        Ok(false)
    } else {
        Err(format!("AccessCheck denied with unexpected Windows error {err}"))
    }
}

/// Independently verify whether an AppContainer token is a Less Privileged AppContainer (LPAC):
/// it must pass a positive control (user + exact package SID) and fail the discriminator
/// (user + `ALL APPLICATION PACKAGES`, which LPAC omits). Fails closed on any API error.
fn verify_lpac_token(token: HANDLE) -> Result<bool, String> {
    let user_buf =
        query_token_buffer(token, TokenUser, std::mem::size_of::<TOKEN_USER>(), "GetTokenInformation (TokenUser)")?;
    // SAFETY: `query_token_buffer` verified the buffer is at least `size_of::<TOKEN_USER>()` and pointer-aligned.
    let user_sid = require_valid_sid(unsafe { (*(user_buf.as_ptr() as *const TOKEN_USER)).User.Sid }, "TokenUser")?;

    let group_buf = query_token_buffer(
        token,
        TokenPrimaryGroup,
        std::mem::size_of::<TOKEN_PRIMARY_GROUP>(),
        "GetTokenInformation (TokenPrimaryGroup)",
    )?;
    // SAFETY: `query_token_buffer` verified the buffer is at least `size_of::<TOKEN_PRIMARY_GROUP>()` and pointer-aligned.
    let group_sid = require_valid_sid(
        unsafe { (*(group_buf.as_ptr() as *const TOKEN_PRIMARY_GROUP)).PrimaryGroup },
        "TokenPrimaryGroup",
    )?;

    let pkg_buf = query_token_buffer(
        token,
        TokenAppContainerSid,
        std::mem::size_of::<TOKEN_APPCONTAINER_INFORMATION>(),
        "GetTokenInformation (TokenAppContainerSid)",
    )?;
    // SAFETY: `query_token_buffer` verified the buffer is at least `size_of::<TOKEN_APPCONTAINER_INFORMATION>()` and pointer-aligned.
    let pkg_sid = require_valid_sid(
        unsafe { (*(pkg_buf.as_ptr() as *const TOKEN_APPCONTAINER_INFORMATION)).TokenAppContainer },
        "TokenAppContainerSid",
    )?;

    let mut any_pkg_buf = [0usize; (SECURITY_MAX_SID_SIZE as usize).div_ceil(std::mem::size_of::<usize>())];
    let mut any_pkg_len = SECURITY_MAX_SID_SIZE;
    // SAFETY: `any_pkg_buf` holds `SECURITY_MAX_SID_SIZE` bytes and is pointer-aligned for a SID.
    let ok = unsafe {
        CreateWellKnownSid(WinBuiltinAnyPackageSid, null_mut(), any_pkg_buf.as_mut_ptr().cast(), &mut any_pkg_len)
    };
    if ok == 0 {
        return Err(last_error("CreateWellKnownSid (WinBuiltinAnyPackageSid)"));
    }
    let any_pkg_sid = require_valid_sid(any_pkg_buf.as_mut_ptr().cast(), "WinBuiltinAnyPackageSid")?;

    let mut imp_raw: HANDLE = null_mut();
    // SAFETY: `token` is an open token with `TOKEN_DUPLICATE`; `imp_raw` is wrapped in `Handle` below.
    let ok = unsafe { DuplicateToken(token, SecurityIdentification, &mut imp_raw) };
    if ok == 0 {
        return Err(last_error("DuplicateToken (SecurityIdentification)"));
    }
    let imp_token = Handle::new(imp_raw, "DuplicateToken")?;

    let exact_pkg_allowed = access_check_sids(imp_token.0, user_sid, group_sid, &[user_sid, pkg_sid])?;
    if !exact_pkg_allowed {
        return Err("LPAC verification positive control (exact package SID) was denied".into());
    }
    let any_pkg_allowed = access_check_sids(imp_token.0, user_sid, group_sid, &[user_sid, any_pkg_sid])?;
    Ok(!any_pkg_allowed)
}

/// What the token of `process` says: (AppContainer, less privileged, capability count).
fn token_facts(process: HANDLE) -> Result<(bool, bool, u32), String> {
    if process.is_null() {
        return Err("OpenProcessToken failed (null process handle)".into());
    }
    let mut token: HANDLE = null_mut();
    // SAFETY: `process` is a valid process handle with query/duplicate rights; the token handle
    // is owned by a guard at once.
    let ok = unsafe { OpenProcessToken(process, TOKEN_QUERY | TOKEN_DUPLICATE, &mut token) };
    if ok == 0 {
        return Err(last_error("OpenProcessToken"));
    }
    let token = Handle::new(token, "OpenProcessToken")?;
    let mut container_val: u32 = 0;
    let mut container_len = 0u32;
    // SAFETY: a 4-byte buffer for a DWORD-valued class (`TokenIsAppContainer`).
    let ok = unsafe {
        GetTokenInformation(
            token.0,
            TokenIsAppContainer,
            (&mut container_val as *mut u32).cast(),
            4,
            &mut container_len,
        )
    };
    if ok == 0 {
        return Err(last_error("GetTokenInformation (TokenIsAppContainer)"));
    }
    let container = container_val != 0;

    let cap_buf = query_token_buffer(
        token.0,
        TokenCapabilities,
        std::mem::size_of::<u32>(),
        "GetTokenInformation (TokenCapabilities)",
    )?;
    // SAFETY: `query_token_buffer` filled `cap_buf` with a `TOKEN_GROUPS`, whose first field is `GroupCount`.
    let count = unsafe { (*(cap_buf.as_ptr() as *const TOKEN_GROUPS)).GroupCount };

    let lpac = if container { verify_lpac_token(token.0)? } else { false };
    Ok((container, lpac, count))
}

pub struct Process {
    process: Handle,
    job: Handle,
}

impl Process {
    fn exit_now(&self) -> Option<Exit> {
        let mut code = 0u32;
        // SAFETY: the process handle is valid; `code` receives its exit code.
        let ok = unsafe { GetExitCodeProcess(self.process.0, &mut code) };
        (ok != 0).then(|| Exit { success: code == 0, description: format!("exit code 0x{code:x}") })
    }

    pub fn try_wait(&mut self) -> std::io::Result<Option<Exit>> {
        // SAFETY: the process handle is valid; a zero timeout only polls.
        let r = unsafe { WaitForSingleObject(self.process.0, 0) };
        Ok(if r == WAIT_OBJECT_0 { self.exit_now() } else { None })
    }

    /// Debug builds only: whether the worker has a handle `value` to `ours`'s object. Asked
    /// from the parent (the worker's own strict handle checks turn a query of an invalid handle
    /// into a crash).
    #[cfg(debug_assertions)]
    pub fn holds_handle(&self, value: u64, ours: &std::fs::File) -> bool {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Foundation::{CompareObjectHandles, DUPLICATE_SAME_ACCESS, DuplicateHandle};
        let mut dup: HANDLE = null_mut();
        // SAFETY: GetCurrentProcess returns this process's pseudo-handle; no arguments.
        let me = unsafe { GetCurrentProcess() };
        // SAFETY: valid process handles (the worker's, and this process's pseudo-handle); the
        // source value is only looked up in the worker's handle table; `dup` receives a new
        // handle in this process, owned by a guard at once.
        let ok = unsafe {
            DuplicateHandle(self.process.0, value as usize as HANDLE, me, &mut dup, 0, 0, DUPLICATE_SAME_ACCESS)
        };
        if ok == 0 {
            return false;
        }
        let dup = Handle(dup);
        // SAFETY: two open handles of this process, compared without being used.
        unsafe { CompareObjectHandles(dup.0, ours.as_raw_handle()) != 0 }
    }

    pub fn kill(&mut self, within: Duration) -> Option<Exit> {
        // SAFETY: the job handle is valid; every process in it is terminated.
        unsafe { TerminateJobObject(self.job.0, 1) };
        let ms = within.as_millis().min(u128::from(u32::MAX - 1)) as u32;
        // SAFETY: the process handle is valid; the wait is bounded.
        let r = unsafe { WaitForSingleObject(self.process.0, ms) };
        if r == WAIT_OBJECT_0 { self.exit_now() } else { None }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: as in `kill`; then the job handle closes (kill on close as well).
        unsafe { TerminateJobObject(self.job.0, 1) };
    }
}

pub fn spawn(program: &Path, args: &[String], options: &Options) -> Result<Spawned, String> {
    let limits = options.limits.clamped();
    // The profile and the program's access are set up by one thread at a time: concurrent
    // first-time registrations of the profile race (the profile isn't complete for the
    // other thread's creation).
    let sid = {
        let _once = SETUP.lock().map_err(|_| "the AppContainer setup lock is poisoned".to_owned())?;
        let sid = container_sid()?;
        grant_program(program, &sid);
        sid
    };
    let job = job(&limits)?;
    let (child_in, parent_in) = pipe(true)?;
    let (child_out, parent_out) = pipe(false)?;
    // A less privileged AppContainer, always (Windows 10 1703 and later): a plain one keeps
    // Winsock and the firewall-filtered network stack (sockets open, traffic filtered); a less
    // privileged one can't start Winsock at all. No fallback: if the system refuses it, the
    // import is refused.
    let (process, thread) = create(program, args, &sid, &job, &child_in, &child_out, true)
        .map_err(|e| format!("the worker couldn't be started contained: {e}"))?;
    if let Err(e) = verify(&process, &job, options) {
        // SAFETY: the process is ours and still suspended: it never ran.
        unsafe { TerminateProcess(process.0, 1) };
        return Err(format!("{e}: the worker was never resumed"));
    }
    // SAFETY: the thread handle is valid and suspended once by CREATE_SUSPENDED.
    let r = unsafe { ResumeThread(thread.0) };
    if r == u32::MAX {
        // SAFETY: as above.
        unsafe { TerminateProcess(process.0, 1) };
        return Err(last_error("ResumeThread"));
    }
    drop((child_in, child_out));
    Ok(Spawned {
        stdin: Box::new(std::fs::File::from(parent_in.into_owned())),
        stdout: Box::new(std::fs::File::from(parent_out.into_owned())),
        process: Public {
            inner: Process { process, job },
            containment: format!(
                "Windows: less privileged AppContainer with no capabilities; job: one process, {} MB, {} s CPU, UI restricted, kill on close; handles: two pipes",
                limits.memory >> 20,
                limits.cpu.as_secs()
            ),
        },
    })
}

fn create(
    program: &Path,
    args: &[String],
    sid: &Sid,
    job: &Handle,
    child_in: &Handle,
    child_out: &Handle,
    lpac: bool,
) -> Result<(Handle, Handle), String> {
    let mut attributes = Attributes::new(if lpac { 5 } else { 4 })?;
    let caps =
        SECURITY_CAPABILITIES { AppContainerSid: sid.0, Capabilities: null_mut(), CapabilityCount: 0, Reserved: 0 };
    attributes.set(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, &caps, std::mem::size_of::<SECURITY_CAPABILITIES>())?;
    let handles: [HANDLE; 2] = [child_in.0, child_out.0];
    attributes.set(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &handles, std::mem::size_of_val(&handles))?;
    let jobs: [HANDLE; 1] = [job.0];
    attributes.set(PROC_THREAD_ATTRIBUTE_JOB_LIST, &jobs, std::mem::size_of_val(&jobs))?;
    let child_policy: u32 = CHILD_PROCESS_RESTRICTED;
    attributes.set(PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, &child_policy, 4)?;
    let opt_out: u32 = ALL_APPLICATION_PACKAGES_OPT_OUT;
    if lpac {
        attributes.set(PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY, &opt_out, 4)?;
    }
    // SAFETY: an all-zero STARTUPINFOEXW is valid; the fields used are set below.
    let mut si: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
    si.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
    si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    si.StartupInfo.hStdInput = child_in.0;
    si.StartupInfo.hStdOutput = child_out.0;
    si.StartupInfo.hStdError = null_mut();
    si.lpAttributeList = attributes.list();
    let mut line = String::new();
    quote(&program.display().to_string(), &mut line);
    for a in args {
        line.push(' ');
        quote(a, &mut line);
    }
    let mut line = wide(&line);
    let application = wide(program);
    // An environment of the system's and the profile's locations only (Windows sets up the
    // AppContainer's own folders from them; without them creation fails with
    // ERROR_ENVVAR_NOT_FOUND). No other variable of the parent is passed on.
    let mut env: Vec<u16> = Vec::new();
    for key in ENVIRONMENT {
        if let Some(v) = std::env::var_os(key) {
            let mut entry = OsStr::new(key).to_os_string();
            entry.push("=");
            entry.push(&v);
            env.extend(wide(&entry));
        }
    }
    if env.is_empty() {
        env.push(0);
    }
    env.push(0);
    let cwd = system_directory()?;
    // SAFETY: an all-zero PROCESS_INFORMATION is valid; filled by the call.
    let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: every pointer is valid for the call: NUL-terminated strings, a double-NUL
    // UTF-16 environment, the extended startup information whose attribute list and values
    // (`caps`, `handles`, `jobs`, policies) are alive in this scope; only the listed handles
    // are inherited. The process starts suspended.
    let ok = unsafe {
        CreateProcessW(
            application.as_ptr(),
            line.as_mut_ptr(),
            null(),
            null(),
            1,
            // No console at all (a console host would be a second process in the job, refused).
            CREATE_SUSPENDED | EXTENDED_STARTUPINFO_PRESENT | DETACHED_PROCESS | CREATE_UNICODE_ENVIRONMENT,
            env.as_ptr().cast(),
            cwd.as_ptr(),
            &si.StartupInfo,
            &mut pi,
        )
    };
    if ok == 0 {
        return Err(last_error(if lpac {
            "CreateProcessW (less privileged AppContainer)"
        } else {
            "CreateProcessW (AppContainer)"
        }));
    }
    Ok((Handle(pi.hProcess), Handle(pi.hThread)))
}

/// The same fail-closed token policy is mandatory on both sides of the worker boundary.
fn require_lpac(container: bool, lpac: bool, caps: u32) -> Result<(), String> {
    if !container || !lpac || caps != 0 {
        return Err(format!(
            "not a less privileged AppContainer without capabilities (container {container}, LPAC {lpac}, {caps} capabilities): refused"
        ));
    }
    Ok(())
}

/// Before resuming: the process is in the job, and its token is a less privileged
/// AppContainer token with no capabilities.
fn verify(process: &Handle, job: &Handle, options: &Options) -> Result<(), String> {
    let mut inside = 0;
    // SAFETY: valid process and job handles; `inside` receives the answer.
    let ok = unsafe { IsProcessInJob(process.0, job.0, &mut inside) };
    if ok == 0 || inside == 0 {
        // SAFETY: valid handles: assign the still-suspended process (systems without the
        // creation-time job list).
        let ok = unsafe { AssignProcessToJobObject(job.0, process.0) };
        // SAFETY: as above.
        let ok2 = unsafe { IsProcessInJob(process.0, job.0, &mut inside) };
        if ok == 0 || ok2 == 0 || inside == 0 {
            return Err("the worker isn't in its job object".into());
        }
    }
    let (container, lpac, caps) = token_facts(process.0)?;
    require_lpac(container, lpac, caps)?;
    if cfg!(debug_assertions) && options.fail_verification_for_test {
        return Err("containment could not be verified (test)".into());
    }
    Ok(())
}

/// In the worker: its own token and job, verified before it reads anything.
pub fn verify_self(limits: &Limits) -> Result<String, String> {
    let limits = limits.clamped();
    // SAFETY: a pseudo-handle to this process; never closed.
    let me = unsafe { GetCurrentProcess() };
    let (container, lpac, caps) = token_facts(me)?;
    require_lpac(container, lpac, caps)?;
    let mut inside = 0;
    // SAFETY: a null job asks about any job.
    let ok = unsafe { IsProcessInJob(me, null_mut(), &mut inside) };
    if ok == 0 || inside == 0 {
        return Err("not in a job object: refused".into());
    }
    // SAFETY: a zeroed structure is valid output space of the size passed; a null job is this
    // process's job.
    let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: as above.
    let ok = unsafe {
        QueryInformationJobObject(
            null_mut(),
            JobObjectExtendedLimitInformation,
            (&mut info as *mut JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            null_mut(),
        )
    };
    if ok == 0 {
        return Err(last_error("QueryInformationJobObject"));
    }
    let b = &info.BasicLimitInformation;
    let need = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
        | JOB_OBJECT_LIMIT_PROCESS_MEMORY
        | JOB_OBJECT_LIMIT_PROCESS_TIME;
    if b.LimitFlags & need != need || b.ActiveProcessLimit != 1 {
        return Err(format!(
            "the job's limits are missing (flags 0x{:x}, {} processes): refused",
            b.LimitFlags, b.ActiveProcessLimit
        ));
    }
    if info.ProcessMemoryLimit == 0 || info.ProcessMemoryLimit as u64 > crate::MAX_LIMITS.memory {
        return Err(format!("the job's memory limit is {} bytes: refused", info.ProcessMemoryLimit));
    }
    Ok(format!(
        "Windows: less privileged AppContainer (confirmed by its token) with no capabilities; job: one process, {} MB, {} s CPU, kill on close (asked: {} MB)",
        info.ProcessMemoryLimit >> 20,
        b.PerProcessUserTimeLimit / 10_000_000,
        limits.memory >> 20
    ))
}

/// Debug builds only: list the user's profile folder (it must be refused).
#[cfg(debug_assertions)]
pub fn probe_profile() -> Result<String, String> {
    let dir = std::path::Path::new("C:\\Users");
    std::fs::read_dir(dir).map(|r| format!("listed {} entries of C:\\Users", r.count())).map_err(|e| e.to_string())
}

/// Debug builds only, for tests in the parent: make `file`'s handle inheritable and return
/// its value, to show that the worker still doesn't get it.
#[cfg(debug_assertions)]
pub fn make_inheritable(file: &std::fs::File) -> Result<u64, String> {
    use std::os::windows::io::AsRawHandle;
    let h = file.as_raw_handle();
    // SAFETY: `h` is the open handle of `file`, borrowed for the call; only its inherit flag
    // changes.
    let ok = unsafe { SetHandleInformation(h, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) };
    if ok == 0 { Err(last_error("SetHandleInformation")) } else { Ok(h as usize as u64) }
}

/// Debug builds only, for tests in the parent: a named pipe server only the test user can
/// open; closed on drop.
#[cfg(debug_assertions)]
pub struct PipeServer(#[allow(dead_code)] Handle);

#[cfg(debug_assertions)]
pub fn pipe_server(name: &str) -> Result<PipeServer, String> {
    use windows_sys::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
    use windows_sys::Win32::System::Pipes::{CreateNamedPipeW, PIPE_TYPE_BYTE};
    let path = wide(name);
    // SAFETY: a NUL-terminated name, default security (the creating user only).
    let h = unsafe { CreateNamedPipeW(path.as_ptr(), PIPE_ACCESS_DUPLEX, PIPE_TYPE_BYTE, 1, 4096, 4096, 0, null()) };
    Handle::new(h, "CreateNamedPipeW").map(PipeServer)
}

#[cfg(test)]
mod lpac_tests {
    use super::*;

    #[test]
    fn only_a_capability_free_lpac_is_admitted() {
        for container in [false, true] {
            for lpac in [false, true] {
                for caps in [0, 1, 10] {
                    assert_eq!(require_lpac(container, lpac, caps).is_ok(), container && lpac && caps == 0);
                }
            }
        }
    }

    #[test]
    fn real_lpac_token_passes_and_ordinary_appcontainer_is_refused() -> Result<(), Box<dyn std::error::Error>> {
        let exe = std::env::current_exe()?;
        let sid = {
            let _once = SETUP.lock().map_err(|_| "AppContainer setup lock poisoned")?;
            let sid = container_sid()?;
            grant_program(&exe, &sid);
            sid
        };
        let opts = Options { limits: crate::MAX_LIMITS, fail_verification_for_test: false };

        let job_lpac = job(&opts.limits.clamped())?;
        let (in_lpac, _p_in_lpac) = pipe(true)?;
        let (out_lpac, _p_out_lpac) = pipe(false)?;
        let (proc_lpac, _thread_lpac) = create(&exe, &[], &sid, &job_lpac, &in_lpac, &out_lpac, true)?;
        let facts_lpac = token_facts(proc_lpac.0);
        let verify_lpac = verify(&proc_lpac, &job_lpac, &opts);
        // SAFETY: `proc_lpac` is a suspended process owned by this test and never resumed.
        unsafe { TerminateProcess(proc_lpac.0, 0) };
        assert_eq!(facts_lpac?, (true, true, 0));
        verify_lpac?;

        let job_ac = job(&opts.limits.clamped())?;
        let (in_ac, _p_in_ac) = pipe(true)?;
        let (out_ac, _p_out_ac) = pipe(false)?;
        let (proc_ac, _thread_ac) = create(&exe, &[], &sid, &job_ac, &in_ac, &out_ac, false)?;
        let facts_ac = token_facts(proc_ac.0);
        let verify_ac = verify(&proc_ac, &job_ac, &opts);
        // SAFETY: `proc_ac` is a suspended process owned by this test and never resumed.
        unsafe { TerminateProcess(proc_ac.0, 0) };
        assert_eq!(facts_ac?, (true, false, 0));
        let err = verify_ac.err().ok_or("ordinary AppContainer must be refused")?;
        assert!(err.contains("not a less privileged AppContainer"), "{err}");
        Ok(())
    }

    #[test]
    fn non_appcontainer_and_invalid_token_are_refused() -> Result<(), Box<dyn std::error::Error>> {
        // SAFETY: `GetCurrentProcess` returns a pseudo-handle to this non-AppContainer test process.
        let me = unsafe { GetCurrentProcess() };
        let (container, lpac, caps) = token_facts(me)?;
        assert!(!container);
        assert!(!lpac);
        assert!(require_lpac(container, lpac, caps).is_err());

        assert!(token_facts(null_mut()).is_err());
        assert!(verify_lpac_token(null_mut()).is_err());
        Ok(())
    }
}
