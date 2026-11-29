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
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HANDLE_FLAG_INHERIT, LocalFree, SetHandleInformation,
    WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::Authorization::{
    EXPLICIT_ACCESS_W, GRANT_ACCESS, GetNamedSecurityInfoW, SE_FILE_OBJECT, SetEntriesInAclW, SetNamedSecurityInfoW,
    TRUSTEE_IS_SID, TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
};
use windows_sys::Win32::Security::Isolation::{CreateAppContainerProfile, DeriveAppContainerSidFromAppContainerName};
use windows_sys::Win32::Security::{
    ACL, DACL_SECURITY_INFORMATION, FreeSid, GetTokenInformation, NO_INHERITANCE, PSECURITY_DESCRIPTOR, PSID,
    SECURITY_ATTRIBUTES, SECURITY_CAPABILITIES, TOKEN_GROUPS, TOKEN_QUERY, TokenCapabilities, TokenIsAppContainer,
    TokenIsLessPrivilegedAppContainer,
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

#[cfg(debug_assertions)]
fn job_without_ui(limits: &Limits) -> Result<Handle, String> {
    let j = job(limits)?;
    let ui = JOBOBJECT_BASIC_UI_RESTRICTIONS { UIRestrictionsClass: 0 };
    // SAFETY: a valid structure of the size passed, read during the call only.
    let ok = unsafe {
        SetInformationJobObject(
            j.0,
            JobObjectBasicUIRestrictions,
            (&ui as *const JOBOBJECT_BASIC_UI_RESTRICTIONS).cast(),
            std::mem::size_of::<JOBOBJECT_BASIC_UI_RESTRICTIONS>() as u32,
        )
    };
    if ok == 0 { Err(last_error("SetInformationJobObject (no UI limits)")) } else { Ok(j) }
}

#[cfg(not(debug_assertions))]
fn job_without_ui(limits: &Limits) -> Result<Handle, String> {
    job(limits)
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

/// What the token of `process` says: (AppContainer, less privileged, capability count).
fn token_facts(process: HANDLE) -> Result<(bool, bool, u32), String> {
    let mut token: HANDLE = null_mut();
    // SAFETY: `process` is a valid process handle with query rights; the token handle is
    // owned by a guard at once.
    let ok = unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) };
    if ok == 0 {
        return Err(last_error("OpenProcessToken"));
    }
    let token = Handle(token);
    let flag = |class| -> Result<bool, String> {
        let mut v: u32 = 0;
        let mut len = 0u32;
        // SAFETY: a 4-byte buffer for a DWORD-valued class.
        let ok = unsafe { GetTokenInformation(token.0, class, (&mut v as *mut u32).cast(), 4, &mut len) };
        if ok == 0 { Err(last_error("GetTokenInformation")) } else { Ok(v != 0) }
    };
    let container = flag(TokenIsAppContainer)?;
    // Not known to older systems: then not less privileged.
    let lpac = flag(TokenIsLessPrivilegedAppContainer).unwrap_or(false);
    let mut len = 0u32;
    // SAFETY: a size query (null buffer, length 0).
    unsafe { GetTokenInformation(token.0, TokenCapabilities, null_mut(), 0, &mut len) };
    if len < std::mem::size_of::<u32>() as u32 {
        return Err(last_error("GetTokenInformation (capabilities size)"));
    }
    let mut buf = vec![0usize; (len as usize).div_ceil(std::mem::size_of::<usize>())];
    // SAFETY: `buf` holds at least `len` bytes, pointer-aligned for TOKEN_GROUPS.
    let ok = unsafe { GetTokenInformation(token.0, TokenCapabilities, buf.as_mut_ptr().cast(), len, &mut len) };
    if ok == 0 {
        return Err(last_error("GetTokenInformation (capabilities)"));
    }
    // SAFETY: the call filled `buf` with a TOKEN_GROUPS, whose first field is the count.
    let count = unsafe { (*(buf.as_ptr() as *const TOKEN_GROUPS)).GroupCount };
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
        // SAFETY: valid process handles (the worker's, and this process's pseudo-handle); the
        // source value is only looked up in the worker's handle table; `dup` receives a new
        // handle in this process, owned by a guard at once.
        let ok = unsafe {
            DuplicateHandle(
                self.process.0,
                value as usize as HANDLE,
                GetCurrentProcess(),
                &mut dup,
                0,
                0,
                DUPLICATE_SAME_ACCESS,
            )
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
    let sid = container_sid()?;
    grant_program(program, &sid);
    let job = job(&limits)?;
    let (child_in, parent_in) = pipe(true)?;
    let (child_out, parent_out) = pipe(false)?;
    // Less privileged first; a plain AppContainer where the system refuses it.
    let mut last = String::new();
    let forced = options.windows_mode_for_test.filter(|_| cfg!(debug_assertions));
    let modes: Vec<bool> = match forced {
        Some((lpac, _)) => vec![lpac],
        None => vec![true, false],
    };
    let job = match forced {
        Some((_, false)) => job_without_ui(&limits)?,
        _ => job,
    };
    for lpac in modes {
        match create(program, args, &limits, &sid, &job, &child_in, &child_out, lpac) {
            Ok((process, thread)) => {
                let verified = verify(&process, &job, options);
                if let Err(e) = verified {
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
                let mode = if lpac { "less privileged AppContainer" } else { "AppContainer" };
                return Ok(Spawned {
                    stdin: Box::new(std::fs::File::from(parent_in.into_owned())),
                    stdout: Box::new(std::fs::File::from(parent_out.into_owned())),
                    process: Public {
                        inner: Process { process, job },
                        containment: format!(
                            "Windows: {mode} with no capabilities; job: one process, {} MB, {} s CPU, UI restricted, kill on close; handles: two pipes",
                            limits.memory >> 20,
                            limits.cpu.as_secs()
                        ),
                    },
                });
            }
            Err(e) => last = e,
        }
    }
    Err(format!("the worker couldn't be started contained: {last}"))
}

#[allow(clippy::too_many_arguments)]
fn create(
    program: &Path,
    args: &[String],
    _limits: &Limits,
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

/// Before resuming: the process is in the job, and its token is an AppContainer token with
/// no capabilities.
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
    let (container, _, caps) = token_facts(process.0)?;
    if !container {
        return Err("the worker's token isn't an AppContainer token".into());
    }
    if caps != 0 {
        return Err(format!("the worker's token has {caps} capabilities"));
    }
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
    if !container || caps != 0 {
        return Err(format!(
            "not in an AppContainer without capabilities (container {container}, {caps} capabilities): refused"
        ));
    }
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
        "Windows: {} with no capabilities; job: one process, {} MB, {} s CPU, kill on close (asked: {} MB)",
        if lpac { "less privileged AppContainer" } else { "AppContainer" },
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
