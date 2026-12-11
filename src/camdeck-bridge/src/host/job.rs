//! Job Object spawner (arch §5.1): the only `unsafe` in the crate.
//!
//! Bridges start through [`JobSpawner`]; helper tools such as the panorama stitcher through
//! [`spawn_helper`] (ADR-0064 helper rules). The child starts inside a fresh Job Object (`PROC_THREAD_ATTRIBUTE_JOB_LIST`) and inherits
//! only its three pipe ends (`PROC_THREAD_ATTRIBUTE_HANDLE_LIST`). Closing the job handle,
//! which happens when the `ChildHandle` is dropped, kills the whole process tree.

use std::ffi::OsStr;
use std::io;
use std::marker::PhantomData;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::sync::Mutex;

use futures::future::BoxFuture;
use windows::Win32::Foundation::{
    HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_OBJECT_0,
};
use windows::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
};
use windows::Win32::System::Threading::{
    BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
    DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, INFINITE,
    InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST, PROCESS_CREATION_FLAGS,
    PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOEXW, UpdateProcThreadAttribute,
    WaitForSingleObject,
};
use windows::core::{PCWSTR, PWSTR};

use super::manifest::{MAX_MEMORY_LIMIT_MB, Manifest};
use super::spawner::{Child, ChildControl, ChildHandle, Spawner};

use camdeck_core::sync::lock;

/// Pipe ends are inheritable only between `SetHandleInformation` and `CreateProcessW`. This
/// lock keeps two of our own spawns from inheriting each other's ends in that window.
static SPAWN_LOCK: Mutex<()> = Mutex::new(());

/// Spawns bridges inside a Job Object with memory and process-count limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JobSpawner {
    /// Per-process memory cap; a manifest may ask for less, never more.
    pub memory_limit_mb: u32,
    pub active_processes: u32,
}

impl Default for JobSpawner {
    fn default() -> Self {
        Self {
            memory_limit_mb: MAX_MEMORY_LIMIT_MB,
            active_processes: 8,
        }
    }
}

impl Spawner for JobSpawner {
    fn spawn(&self, m: &Manifest, data_dir: &Path, extra_args: &[String]) -> io::Result<Child> {
        let memory_mb = m
            .memory_limit_mb
            .map_or(self.memory_limit_mb, |mb| mb.min(self.memory_limit_mb));
        let args: Vec<String> = std::iter::once("--stdio".to_owned())
            .chain(extra_args.iter().cloned())
            .collect();
        let limits = JobLimits {
            memory_mb,
            active_processes: self.active_processes,
            priority: PROCESS_CREATION_FLAGS(0),
        };
        spawn_in_job(&m.exec, data_dir, &args, limits)
    }
}

/// Starts a helper tool next to the app (ADR-0064 helper rules): inside a kill-on-close Job
/// Object capped at `memory_limit_mb` and one process, with no window, at below-normal
/// priority, with a minimal environment and only its own three pipes inherited. Dropping the
/// returned [`Child`]'s handle kills it.
pub fn spawn_helper(
    exec: &Path,
    data_dir: &Path,
    args: &[String],
    memory_limit_mb: u32,
) -> io::Result<Child> {
    let limits = JobLimits {
        memory_mb: memory_limit_mb,
        active_processes: 1,
        priority: BELOW_NORMAL_PRIORITY_CLASS,
    };
    spawn_in_job(exec, data_dir, args, limits)
}

/// The limits of one spawned process tree.
struct JobLimits {
    memory_mb: u32,
    active_processes: u32,
    priority: PROCESS_CREATION_FLAGS,
}

fn spawn_in_job(
    exec: &Path,
    data_dir: &Path,
    args: &[String],
    limits: JobLimits,
) -> io::Result<Child> {
    let tmp = data_dir.join("tmp");
    std::fs::create_dir_all(&tmp)?;
    let exe_dir = exec
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "exec has no directory"))?;
    let system_root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let env = env_block(&[
        ("PATH", exe_dir.as_os_str()),
        ("SystemRoot", &system_root),
        ("TEMP", tmp.as_os_str()),
        ("TMP", tmp.as_os_str()),
    ]);
    let cmdline = command_line(exec, args)?;
    let job = create_job(limits.memory_mb, limits.active_processes)?;

    let (stdin_r, stdin_w) = io::pipe()?;
    let (stdout_r, stdout_w) = io::pipe()?;
    let (stderr_r, stderr_w) = io::pipe()?;
    let child_ends: [OwnedHandle; 3] = [stdin_r.into(), stdout_w.into(), stderr_w.into()];
    let (process, pid) = {
        let _guard = lock(&SPAWN_LOCK);
        for h in &child_ends {
            set_inheritable(h)?;
        }
        let place = Place {
            cwd: data_dir,
            env: &env,
            priority: limits.priority,
        };
        create_process(exec, cmdline, &place, &child_ends, &job)?
    };
    // The child has its own copies; ours must close so EOF reaches both sides.
    drop(child_ends);

    let stdin = tokio::process::ChildStdin::from_std(std::process::ChildStdin::from(
        OwnedHandle::from(stdin_w),
    ))?;
    let stdout = tokio::process::ChildStdout::from_std(std::process::ChildStdout::from(
        OwnedHandle::from(stdout_r),
    ))?;
    let stderr = tokio::process::ChildStderr::from_std(std::process::ChildStderr::from(
        OwnedHandle::from(stderr_r),
    ))?;
    Ok(Child {
        stdin: Box::new(stdin),
        stdout: Box::new(stdout),
        stderr: Box::new(stderr),
        handle: ChildHandle::new(JobChild { job, process, pid }),
    })
}

/// Where and how a new process runs.
struct Place<'a> {
    cwd: &'a Path,
    /// A double-NUL UTF-16 environment block.
    env: &'a [u16],
    priority: PROCESS_CREATION_FLAGS,
}

/// The job and process handles of one spawned bridge. Dropping it closes the job.
struct JobChild {
    job: OwnedHandle,
    process: OwnedHandle,
    pid: u32,
}

impl ChildControl for JobChild {
    fn kill(&self) {
        // SAFETY: `self.job` is an open job handle owned by `self` for the whole call.
        if let Err(e) = unsafe { TerminateJobObject(raw(&self.job), 1) } {
            tracing::debug!(pid = self.pid, %e, "TerminateJobObject failed");
        }
    }

    fn wait(&self) -> BoxFuture<'static, Option<i32>> {
        let process = self.process.try_clone();
        Box::pin(async move {
            let process = process.ok()?;
            tokio::task::spawn_blocking(move || wait_exit(&process))
                .await
                .ok()
                .flatten()
        })
    }

    fn pid(&self) -> u32 {
        self.pid
    }

    fn peak_memory_bytes(&self) -> Option<u64> {
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        // SAFETY: `self.job` is an open job handle owned by `self`; `info` is a live, writable
        // JOBOBJECT_EXTENDED_LIMIT_INFORMATION and the size passed matches it.
        let queried = unsafe {
            QueryInformationJobObject(
                Some(raw(&self.job)),
                JobObjectExtendedLimitInformation,
                (&raw mut info).cast(),
                size_of_val(&info) as u32,
                None,
            )
        };
        match queried {
            Ok(()) => Some(info.PeakProcessMemoryUsed as u64),
            Err(e) => {
                tracing::debug!(pid = self.pid, %e, "QueryInformationJobObject failed");
                None
            }
        }
    }
}

fn wait_exit(process: &OwnedHandle) -> Option<i32> {
    // SAFETY: `process` is an open process handle that outlives the call.
    if unsafe { WaitForSingleObject(raw(process), INFINITE) } != WAIT_OBJECT_0 {
        return None;
    }
    let mut code = 0u32;
    // SAFETY: valid process handle; `code` is a live, writable u32.
    unsafe { GetExitCodeProcess(raw(process), &mut code) }.ok()?;
    // Exit codes such as 0xC0000005 are reported as their i32 bit pattern.
    Some(code.cast_signed())
}

fn raw(h: &OwnedHandle) -> HANDLE {
    HANDLE(h.as_raw_handle())
}

fn create_job(memory_mb: u32, active_processes: u32) -> io::Result<OwnedHandle> {
    // SAFETY: no security attributes and no name; the call has no other preconditions.
    let h = unsafe { CreateJobObjectW(None, PCWSTR::null()) }?;
    // SAFETY: `h` is a fresh handle that nothing else owns.
    let job = unsafe { OwnedHandle::from_raw_handle(h.0) };
    let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION
        | JOB_OBJECT_LIMIT_PROCESS_MEMORY
        | JOB_OBJECT_LIMIT_ACTIVE_PROCESS;
    info.BasicLimitInformation.ActiveProcessLimit = active_processes;
    info.ProcessMemoryLimit = memory_mb as usize * 1024 * 1024;
    // SAFETY: `info` is a valid JOBOBJECT_EXTENDED_LIMIT_INFORMATION and the size matches it.
    unsafe {
        SetInformationJobObject(
            raw(&job),
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            size_of_val(&info) as u32,
        )
    }?;
    Ok(job)
}

fn set_inheritable(h: &OwnedHandle) -> io::Result<()> {
    // SAFETY: `h` is an open handle owned by the caller for the whole call.
    unsafe { SetHandleInformation(raw(h), HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT) }?;
    Ok(())
}

/// A `PROC_THREAD_ATTRIBUTE_LIST` whose attribute values borrow from `'a`.
struct AttrList<'a> {
    buf: Vec<usize>,
    _values: PhantomData<&'a ()>,
}

impl<'a> AttrList<'a> {
    fn new(count: u32) -> io::Result<Self> {
        let mut size = 0usize;
        // SAFETY: with no list this call only writes the required size into `size`; it
        // reports ERROR_INSUFFICIENT_BUFFER by design, so its result is ignored.
        let _ = unsafe { InitializeProcThreadAttributeList(None, count, None, &mut size) };
        let mut list = Self {
            buf: vec![0usize; size.div_ceil(size_of::<usize>())],
            _values: PhantomData,
        };
        // SAFETY: `buf` is pointer-aligned, at least `size` bytes, and its heap block does
        // not move for the lifetime of `list`.
        unsafe { InitializeProcThreadAttributeList(Some(list.ptr()), count, None, &mut size) }?;
        Ok(list)
    }

    fn ptr(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        LPPROC_THREAD_ATTRIBUTE_LIST(self.buf.as_mut_ptr().cast())
    }

    fn set(&mut self, attribute: u32, values: &'a [HANDLE]) -> io::Result<()> {
        let list = self.ptr();
        // SAFETY: the list was initialised in `new`; `values` outlives the list (`'a`), as
        // the API stores the pointer rather than copying the values.
        unsafe {
            UpdateProcThreadAttribute(
                list,
                0,
                attribute as usize,
                Some(values.as_ptr().cast()),
                size_of_val(values),
                None,
                None,
            )
        }?;
        Ok(())
    }
}

impl Drop for AttrList<'_> {
    fn drop(&mut self) {
        // SAFETY: the list was initialised in `new` and is deleted exactly once here.
        unsafe { DeleteProcThreadAttributeList(self.ptr()) };
    }
}

fn create_process(
    exec: &Path,
    mut cmdline: Vec<u16>,
    place: &Place<'_>,
    child_ends: &[OwnedHandle; 3],
    job: &OwnedHandle,
) -> io::Result<(OwnedHandle, u32)> {
    let app = wide(exec.as_os_str());
    let cwd = wide(place.cwd.as_os_str());
    let inherit = child_ends.each_ref().map(raw);
    let jobs = [raw(job)];
    let mut attrs = AttrList::new(2)?;
    attrs.set(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &inherit)?;
    attrs.set(PROC_THREAD_ATTRIBUTE_JOB_LIST, &jobs)?;

    let mut si = STARTUPINFOEXW::default();
    si.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    si.StartupInfo.hStdInput = inherit[0];
    si.StartupInfo.hStdOutput = inherit[1];
    si.StartupInfo.hStdError = inherit[2];
    si.lpAttributeList = attrs.ptr();
    let mut pi = PROCESS_INFORMATION::default();
    // SAFETY: every pointer refers to a live, NUL-terminated buffer owned by this frame;
    // `cmdline` is mutable as CreateProcessW requires; `si` is a STARTUPINFOEXW whose `cb`
    // and EXTENDED_STARTUPINFO_PRESENT match; `env` is a double-NUL UTF-16 block.
    unsafe {
        CreateProcessW(
            PCWSTR(app.as_ptr()),
            Some(PWSTR(cmdline.as_mut_ptr())),
            None,
            None,
            true,
            EXTENDED_STARTUPINFO_PRESENT
                | CREATE_NO_WINDOW
                | CREATE_UNICODE_ENVIRONMENT
                | place.priority,
            Some(place.env.as_ptr().cast()),
            PCWSTR(cwd.as_ptr()),
            &si.StartupInfo,
            &mut pi,
        )
    }?;
    // SAFETY: CreateProcessW succeeded, so both handles are open and owned by us alone.
    let (process, thread) = unsafe {
        (
            OwnedHandle::from_raw_handle(pi.hProcess.0),
            OwnedHandle::from_raw_handle(pi.hThread.0),
        )
    };
    drop(thread);
    Ok((process, pi.dwProcessId))
}

fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

/// `"<exec>" <args…>` as a NUL-terminated UTF-16 string, quoted per the MSVC rules.
fn command_line(exec: &Path, args: &[String]) -> io::Result<Vec<u16>> {
    let exec = exec
        .to_str()
        .filter(|s| !s.contains('"'))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "unusable exec path"))?;
    let mut line = format!("\"{exec}\"");
    for arg in args {
        line.push(' ');
        quote_arg(arg, &mut line);
    }
    Ok(wide(OsStr::new(&line)))
}

fn quote_arg(arg: &str, out: &mut String) {
    if !arg.is_empty() && !arg.contains([' ', '\t', '\n', '\x0b', '"']) {
        out.push_str(arg);
        return;
    }
    out.push('"');
    let mut backslashes = 0usize;
    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            _ => {
                out.extend(std::iter::repeat_n('\\', backslashes));
                out.push(c);
                backslashes = 0;
            }
        }
    }
    out.extend(std::iter::repeat_n('\\', backslashes * 2));
    out.push('"');
}

/// A `CREATE_UNICODE_ENVIRONMENT` block: `NAME=value\0` sorted by upper-cased name, then `\0`.
fn env_block(vars: &[(&str, &OsStr)]) -> Vec<u16> {
    let mut sorted = vars.to_vec();
    sorted.sort_by_key(|(k, _)| k.to_uppercase());
    let mut block = Vec::new();
    for (k, v) in sorted {
        block.extend(k.encode_utf16());
        block.push(u16::from(b'='));
        block.extend(v.encode_wide());
        block.push(0);
    }
    block.push(0);
    block
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quoted(arg: &str) -> String {
        let mut s = String::new();
        quote_arg(arg, &mut s);
        s
    }

    #[tokio::test]
    async fn helper_job_reports_its_peak_memory() {
        let data = tempfile::tempdir().unwrap();
        let system = std::env::var_os("SystemRoot").unwrap();
        let cmd = Path::new(&system).join("System32").join("cmd.exe");
        let child = spawn_helper(&cmd, data.path(), &["/c".into(), "exit 0".into()], 64).unwrap();
        assert_eq!(child.handle.wait().await, Some(0));
        let peak = child.handle.peak_memory_bytes().unwrap();
        assert!(peak > 0, "a process that ran committed some memory");
        assert!(peak < 64 * 1024 * 1024, "the job cap held: {peak}");
    }

    #[test]
    fn quote_arg_follows_msvc_rules() {
        assert_eq!(quoted("--hang"), "--hang");
        assert_eq!(quoted(""), "\"\"");
        assert_eq!(quoted("a b"), "\"a b\"");
        assert_eq!(quoted(r#"a"b"#), r#""a\"b""#);
        assert_eq!(quoted(r"c:\x y\"), r#""c:\x y\\""#);
        assert_eq!(quoted(r#"a\"b c"#), r#""a\\\"b c""#);
    }

    #[test]
    fn command_line_starts_with_quoted_exec_and_stdio() {
        let line = command_line(
            Path::new(r"C:\b\fake.exe"),
            &["--stdio".into(), "--crash-after".into(), "3".into()],
        )
        .unwrap();
        assert_eq!(
            String::from_utf16(&line).unwrap(),
            "\"C:\\b\\fake.exe\" --stdio --crash-after 3\0"
        );
    }

    #[test]
    fn env_block_is_sorted_and_double_nul_terminated() {
        let block = env_block(&[
            ("TMP", OsStr::new("t")),
            ("PATH", OsStr::new("p")),
            ("SystemRoot", OsStr::new("s")),
        ]);
        assert_eq!(
            String::from_utf16(&block).unwrap(),
            "PATH=p\0SystemRoot=s\0TMP=t\0\0"
        );
    }

    #[test]
    fn job_spawner_defaults() {
        let s = JobSpawner::default();
        assert_eq!((s.memory_limit_mb, s.active_processes), (256, 8));
    }
}
