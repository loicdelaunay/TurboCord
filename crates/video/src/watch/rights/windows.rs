//! An AppContainer: Windows gives the process nothing of ours from its start, neither files nor
//! network. It only finds its own program and Cisco's library, which are opened to it by name.
//!
//! Where that fails, the process lowers itself: it then no longer writes anywhere and starts
//! nothing, but may still read and use the network. `docs/VOICE.md` says so.

use super::{Pipes, Way};
use crate::watch::{Which, process};
use std::{
    ffi::{OsStr, OsString, c_void},
    fs::File,
    io, mem,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
    ptr,
    sync::Arc,
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, HANDLE_FLAG_INHERIT, HLOCAL, LUID, LocalFree, SetHandleInformation},
        Security::{
            ACL, AdjustTokenPrivileges, AllocateAndInitializeSid,
            Authorization::{
                EXPLICIT_ACCESS_W, GetNamedSecurityInfoW, SE_FILE_OBJECT, SET_ACCESS, SetEntriesInAclW,
                SetNamedSecurityInfoW, TRUSTEE_IS_SID, TRUSTEE_W,
            },
            DACL_SECURITY_INFORMATION, FreeSid, GetTokenInformation,
            Isolation::{CreateAppContainerProfile, DeriveAppContainerSidFromAppContainerName},
            LUID_AND_ATTRIBUTES, NO_INHERITANCE, PSECURITY_DESCRIPTOR, PSID, SE_PRIVILEGE_REMOVED, SECURITY_ATTRIBUTES,
            SECURITY_CAPABILITIES, SID_AND_ATTRIBUTES, SID_IDENTIFIER_AUTHORITY, SetTokenInformation,
            TOKEN_ADJUST_DEFAULT, TOKEN_ADJUST_PRIVILEGES, TOKEN_MANDATORY_LABEL, TOKEN_PRIVILEGES, TOKEN_QUERY,
            TokenIntegrityLevel, TokenIsAppContainer, TokenPrivileges,
        },
        Storage::FileSystem::{FILE_GENERIC_EXECUTE, FILE_GENERIC_READ},
        System::{
            Console::{GetStdHandle, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE},
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
                JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
                JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
            },
            Pipes::CreatePipe,
            SystemServices::{
                PROCESS_MITIGATION_CHILD_PROCESS_POLICY, PROCESS_MITIGATION_DYNAMIC_CODE_POLICY,
                PROCESS_MITIGATION_EXTENSION_POINT_DISABLE_POLICY, PROCESS_MITIGATION_IMAGE_LOAD_POLICY,
                SE_GROUP_INTEGRITY,
            },
            Threading::{
                CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
                EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess, InitializeProcThreadAttributeList,
                LPPROC_THREAD_ATTRIBUTE_LIST, OpenProcessToken, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
                PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, PROCESS_INFORMATION, PROCESS_MITIGATION_POLICY,
                ProcessChildProcessPolicy, ProcessDynamicCodePolicy, ProcessExtensionPointDisablePolicy,
                ProcessImageLoadPolicy, STARTF_USESTDHANDLES, STARTUPINFOEXW, SetProcessMitigationPolicy,
                TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
            },
        },
    },
    core::{PCWSTR, PWSTR, w},
};

/// Of the process, whatever it decodes: sixteen pictures of the largest size, and as much again.
const MEMORY: usize = 768 << 20;
const CONTAINER: PCWSTR = w!("TurboCord.VideoDecoder");
/// Nothing else of our environment, which may hold secrets.
const KEPT: [&str; 2] = ["SystemRoot", "windir"];

type Ended = Arc<dyn Fn() + Send + Sync>;

pub fn spawn(program: &Path, args: &[OsString], which: &Which, way: Way) -> io::Result<(Pipes, Ended)> {
    match way {
        Way::Own => process::spawn(program, args, &KEPT),
        Way::Container => contained(program, args, which),
    }
}

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

struct Sid(PSID);

impl Drop for Sid {
    fn drop(&mut self) {
        // SAFETY: made by a function that says to free it so.
        unsafe { FreeSid(self.0) };
    }
}

fn container() -> io::Result<Sid> {
    // SAFETY: texts that end with a zero.
    let sid = unsafe {
        CreateAppContainerProfile(CONTAINER, w!("TurboCord"), w!("Decodes the videos of others"), None)
            // It exists from the second time on.
            .or_else(|_| DeriveAppContainerSidFromAppContainerName(CONTAINER))
    };
    Ok(Sid(sid?))
}

/// Lets the container read one file of ours.
fn open_to(path: &Path, sid: &Sid) -> io::Result<()> {
    let name = wide(path.as_os_str());
    let mut acl: *mut ACL = ptr::null_mut();
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    let entry = EXPLICIT_ACCESS_W {
        grfAccessPermissions: (FILE_GENERIC_READ | FILE_GENERIC_EXECUTE).0,
        grfAccessMode: SET_ACCESS,
        grfInheritance: NO_INHERITANCE,
        Trustee: TRUSTEE_W { TrusteeForm: TRUSTEE_IS_SID, ptstrName: PWSTR(sid.0.0.cast()), ..Default::default() },
    };
    let mut wider: *mut ACL = ptr::null_mut();
    // SAFETY: the list belongs to the descriptor, freed after its last use; so is the wider one.
    unsafe {
        let name = PCWSTR(name.as_ptr());
        let what = DACL_SECURITY_INFORMATION;
        GetNamedSecurityInfoW(name, SE_FILE_OBJECT, what, None, None, Some(&mut acl), None, &mut descriptor).ok()?;
        let done = SetEntriesInAclW(Some(&[entry]), Some(acl), &mut wider)
            .ok()
            .and_then(|()| SetNamedSecurityInfoW(name, SE_FILE_OBJECT, what, None, None, Some(wider), None).ok());
        LocalFree(Some(HLOCAL(wider.cast())));
        LocalFree(Some(HLOCAL(descriptor.0)));
        Ok(done?)
    }
}

/// The end that the other process gets, then ours.
fn pipe(theirs_reads: bool) -> io::Result<(OwnedHandle, OwnedHandle)> {
    let inherited = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        bInheritHandle: true.into(),
        ..Default::default()
    };
    let (mut read, mut write) = (HANDLE::default(), HANDLE::default());
    // SAFETY: two places for two new handles, owned from there on.
    let (read, write) = unsafe {
        CreatePipe(&mut read, &mut write, Some(&inherited), 1 << 20)?;
        (OwnedHandle::from_raw_handle(read.0), OwnedHandle::from_raw_handle(write.0))
    };
    let (theirs, ours) = if theirs_reads { (read, write) } else { (write, read) };
    // SAFETY: a handle that we own.
    unsafe { SetHandleInformation(HANDLE(ours.as_raw_handle()), HANDLE_FLAG_INHERIT.0, Default::default())? };
    Ok((theirs, ours))
}

/// Freed once the process is made.
struct Attributes(Vec<u64>);

impl Attributes {
    fn new(count: u32) -> io::Result<Self> {
        let mut size = 0;
        // SAFETY: only tells the size, by failing.
        let _ = unsafe { InitializeProcThreadAttributeList(None, count, None, &mut size) };
        let mut list = Self(vec![0; size.div_ceil(8)]);
        // SAFETY: as large as it said.
        unsafe { InitializeProcThreadAttributeList(Some(list.list()), count, None, &mut size)? };
        Ok(list)
    }

    fn list(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        LPPROC_THREAD_ATTRIBUTE_LIST(self.0.as_mut_ptr().cast())
    }

    /// `value` must live as long as the list.
    fn set<T>(&mut self, name: u32, value: &[T]) -> io::Result<()> {
        let (at, size) = (value.as_ptr().cast::<c_void>(), size_of_val(value));
        // SAFETY: a place that the caller keeps, and its size.
        unsafe { UpdateProcThreadAttribute(self.list(), 0, name as usize, Some(at), size, None, None)? };
        Ok(())
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        let list = self.list();
        // SAFETY: made by `new`.
        unsafe { DeleteProcThreadAttributeList(list) };
    }
}

fn contained(program: &Path, args: &[OsString], which: &Which) -> io::Result<(Pipes, Ended)> {
    let sid = container()?;
    open_to(program, &sid)?;
    if let Which::Cisco(library) = which {
        open_to(library, &sid)?;
    }
    // Quoted as every program expects: neither a path nor what we say holds a quote.
    let mut line = OsString::new();
    for part in [program.as_os_str()].into_iter().chain(args.iter().map(OsString::as_os_str)) {
        line.push("\"");
        line.push(part);
        line.push("\" ");
    }
    let (name, mut line) = (wide(program.as_os_str()), wide(&line));
    let mut environment = Vec::new();
    for (name, value) in KEPT.iter().filter_map(|name| Some((name, std::env::var_os(name)?))) {
        environment.extend(OsStr::new(name).encode_wide().chain([u16::from(b'=')]).chain(wide(&value)));
    }
    environment.push(0);
    let (stdin, input) = pipe(true)?;
    let (stdout, output) = pipe(false)?;
    let handles = [HANDLE(stdin.as_raw_handle()), HANDLE(stdout.as_raw_handle())];
    // Without a single capability: not even the network.
    let capabilities = [SECURITY_CAPABILITIES { AppContainerSid: sid.0, ..Default::default() }];
    let mut attributes = Attributes::new(2)?;
    attributes.set(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, &capabilities)?;
    attributes.set(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &handles)?;
    let mut start = STARTUPINFOEXW { lpAttributeList: attributes.list(), ..Default::default() };
    start.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    start.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    (start.StartupInfo.hStdInput, start.StartupInfo.hStdOutput) = (handles[0], handles[1]);
    // Ours may be a folder that it cannot open.
    let folder = std::env::var_os("SystemRoot").map(|root| wide(Path::new(&root).join("System32").as_os_str()));
    let folder = folder.as_ref().map_or(PCWSTR::null(), |folder| PCWSTR(folder.as_ptr()));
    let mut made = PROCESS_INFORMATION::default();
    // SAFETY: everything that is pointed to lives until the call returns, and the line may be changed.
    unsafe {
        CreateProcessW(
            PCWSTR(name.as_ptr()),
            Some(PWSTR(line.as_mut_ptr())),
            None,
            None,
            true,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_NO_WINDOW,
            Some(environment.as_ptr().cast()),
            folder,
            &start.StartupInfo,
            &mut made,
        )?;
        let _ = CloseHandle(made.hThread);
    }
    // SAFETY: a new handle, ours alone.
    let process = unsafe { OwnedHandle::from_raw_handle(made.hProcess.0) };
    let end = move || {
        let process = HANDLE(process.as_raw_handle());
        // SAFETY: a handle that lives as long as this function.
        unsafe {
            let _ = TerminateProcess(process, 1);
            WaitForSingleObject(process, 1000);
        }
    };
    Ok((Pipes { input: input.into(), output: output.into() }, Arc::new(end)))
}

pub fn standard_files() -> (File, File) {
    let file = |which| {
        // SAFETY: called once, first thing, by a process that uses neither in another way.
        unsafe { File::from_raw_handle(GetStdHandle(which).unwrap_or_default().0) }
    };
    (file(STD_INPUT_HANDLE), file(STD_OUTPUT_HANDLE))
}

/// Only the two pipes were given.
pub fn close_the_rest() {}

pub fn give_up(way: Way, _: &Which) -> Option<()> {
    // SAFETY: about this process alone, with structures of the sizes that are given.
    unsafe {
        // First, while it may still open itself.
        match way {
            Way::Container => is_contained()?,
            Way::Own => lower()?,
        }
        let job = CreateJobObjectW(None, PCWSTR::null()).ok()?;
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_ACTIVE_PROCESS
            | JOB_OBJECT_LIMIT_PROCESS_MEMORY
            | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
        limits.BasicLimitInformation.ActiveProcessLimit = 1;
        limits.ProcessMemoryLimit = MEMORY;
        let size = size_of_val(&limits) as u32;
        SetInformationJobObject(job, JobObjectExtendedLimitInformation, ptr::from_ref(&limits).cast(), size).ok()?;
        AssignProcessToJobObject(job, GetCurrentProcess()).ok()?;

        // Memory is never to be executed any more.
        let mut code = PROCESS_MITIGATION_DYNAMIC_CODE_POLICY::default();
        code.Anonymous.Flags = 1;
        policy(ProcessDynamicCodePolicy, &code)?;
        // What follows forbids once more what is forbidden above, or closes what others open in
        // every process. Not every version of Windows has all of it.
        let mut child = PROCESS_MITIGATION_CHILD_PROCESS_POLICY::default();
        child.Anonymous.Flags = 1;
        let _ = policy(ProcessChildProcessPolicy, &child);
        // No library of a stranger, from the network or from where programs without rights write.
        let mut images = PROCESS_MITIGATION_IMAGE_LOAD_POLICY::default();
        images.Anonymous.Flags = 0b11;
        let _ = policy(ProcessImageLoadPolicy, &images);
        let mut hooks = PROCESS_MITIGATION_EXTENSION_POINT_DISABLE_POLICY::default();
        hooks.Anonymous.Flags = 1;
        let _ = policy(ProcessExtensionPointDisablePolicy, &hooks);
        Some(())
    }
}

unsafe fn policy<T>(which: PROCESS_MITIGATION_POLICY, value: &T) -> Option<()> {
    // SAFETY: the caller gives the structure that goes with the name.
    unsafe { SetProcessMitigationPolicy(which, ptr::from_ref(value).cast(), size_of::<T>()).ok() }
}

unsafe fn token(access: windows::Win32::Security::TOKEN_ACCESS_MASK) -> Option<OwnedHandle> {
    let mut token = HANDLE::default();
    // SAFETY: a place for a new handle, owned from there on.
    unsafe {
        OpenProcessToken(GetCurrentProcess(), access, &mut token).ok()?;
        Some(OwnedHandle::from_raw_handle(token.0))
    }
}

unsafe fn is_contained() -> Option<()> {
    let (mut contained, mut size) = (0u32, 0);
    // SAFETY: this information is one number.
    unsafe {
        let token = token(TOKEN_QUERY)?;
        let place = Some(ptr::from_mut(&mut contained).cast());
        GetTokenInformation(HANDLE(token.as_raw_handle()), TokenIsAppContainer, place, 4, &mut size).ok()?;
    }
    (contained == 1).then_some(())
}

/// No privilege any more, and the lowest integrity, for good.
unsafe fn lower() -> Option<()> {
    // SAFETY: the list of privileges is read where Windows wrote it, one by one.
    unsafe {
        let token = token(TOKEN_QUERY | TOKEN_ADJUST_PRIVILEGES | TOKEN_ADJUST_DEFAULT)?;
        let token = HANDLE(token.as_raw_handle());
        let mut size = 0;
        let _ = GetTokenInformation(token, TokenPrivileges, None, 0, &mut size);
        let mut held = vec![0u32; (size as usize).div_ceil(4).max(1)];
        GetTokenInformation(token, TokenPrivileges, Some(held.as_mut_ptr().cast()), size, &mut size).ok()?;
        // A count, then a number of 64 bits and flags for each.
        for &[low, high, _] in held[1..].as_chunks().0.iter().take(held[0] as usize) {
            let luid = LUID { LowPart: low, HighPart: high as i32 };
            let one = TOKEN_PRIVILEGES {
                PrivilegeCount: 1,
                Privileges: [LUID_AND_ATTRIBUTES { Luid: luid, Attributes: SE_PRIVILEGE_REMOVED }],
            };
            AdjustTokenPrivileges(token, false, Some(&one), 0, None, None).ok()?;
        }
        // S-1-16-0
        let authority = SID_IDENTIFIER_AUTHORITY { Value: [0, 0, 0, 0, 0, 16] };
        let mut sid = PSID::default();
        AllocateAndInitializeSid(&authority, 1, 0, 0, 0, 0, 0, 0, 0, 0, &mut sid).ok()?;
        let sid = Sid(sid);
        let label =
            TOKEN_MANDATORY_LABEL { Label: SID_AND_ATTRIBUTES { Sid: sid.0, Attributes: SE_GROUP_INTEGRITY as u32 } };
        let size = mem::size_of_val(&label) as u32;
        SetTokenInformation(token, TokenIntegrityLevel, ptr::from_ref(&label).cast(), size).ok()
    }
}
