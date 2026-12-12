//! Запуск WinPython в AppContainer без сетевых возможностей. Ограничения Job Object
//! назначаются до первой инструкции дочернего процесса. При сбое обычного запуска нет.
use std::{
    ffi::{c_void, OsStr},
    mem::{size_of, zeroed},
    os::windows::{ffi::OsStrExt, process::CommandExt},
    path::Path,
    process::Command,
    ptr::{null, null_mut},
};

type Ptr = *mut c_void;
#[repr(C)]
struct SecurityCapabilities {
    sid: Ptr,
    caps: Ptr,
    count: u32,
    reserved: u32,
}
#[repr(C)]
struct StartupEx {
    cb: u32,
    reserved: Ptr,
    desktop: Ptr,
    title: Ptr,
    geometry: [u32; 7],
    flags: u32,
    show: u16,
    reserved2: u16,
    bytes: Ptr,
    input: Ptr,
    output: Ptr,
    error: Ptr,
    attrs: Ptr,
}
#[repr(C)]
struct ProcessInfo {
    process: Ptr,
    thread: Ptr,
    pid: u32,
    tid: u32,
}
#[repr(C)]
struct BasicLimits {
    process_time: i64,
    job_time: i64,
    flags: u32,
    min_set: usize,
    max_set: usize,
    active: u32,
    affinity: usize,
    priority: u32,
    scheduling: u32,
}
#[repr(C)]
struct Limits {
    basic: BasicLimits,
    io: [u64; 6],
    process_memory: usize,
    job_memory: usize,
    peak_process: usize,
    peak_job: usize,
}

#[link(name = "kernel32")]
extern "system" {
    fn InitializeProcThreadAttributeList(list: Ptr, n: u32, flags: u32, bytes: *mut usize) -> i32;
    fn UpdateProcThreadAttribute(
        list: Ptr,
        flags: u32,
        attr: usize,
        value: Ptr,
        size: usize,
        prev: Ptr,
        len: Ptr,
    ) -> i32;
    fn DeleteProcThreadAttributeList(list: Ptr);
    fn CreateProcessW(
        exe: *const u16,
        cmd: *mut u16,
        pa: Ptr,
        ta: Ptr,
        inherit: i32,
        flags: u32,
        env: Ptr,
        dir: *const u16,
        si: *mut StartupEx,
        pi: *mut ProcessInfo,
    ) -> i32;
    fn CreateJobObjectW(attr: Ptr, name: *const u16) -> Ptr;
    fn SetInformationJobObject(job: Ptr, class: i32, info: Ptr, len: u32) -> i32;
    fn AssignProcessToJobObject(job: Ptr, process: Ptr) -> i32;
    fn ResumeThread(thread: Ptr) -> u32;
    fn WaitForSingleObject(handle: Ptr, ms: u32) -> u32;
    fn GetExitCodeProcess(handle: Ptr, code: *mut u32) -> i32;
    fn TerminateProcess(handle: Ptr, code: u32) -> i32;
    fn CloseHandle(handle: Ptr) -> i32;
    fn LocalFree(handle: Ptr) -> Ptr;
}
#[link(name = "userenv")]
extern "system" {
    fn DeriveAppContainerSidFromAppContainerName(name: *const u16, sid: *mut Ptr) -> i32;
}
#[link(name = "advapi32")]
extern "system" {
    fn FreeSid(sid: Ptr) -> Ptr;
    fn ConvertSidToStringSidW(sid: Ptr, out: *mut *mut u16) -> i32;
}
fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}
fn fail(step: &str) -> String {
    format!(
        "Изоляция Python ({step}): {}",
        std::io::Error::last_os_error()
    )
}
struct Handle(Ptr);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}
struct Sid(Ptr);
impl Drop for Sid {
    fn drop(&mut self) {
        unsafe {
            FreeSid(self.0);
        }
    }
}
struct Attributes(Ptr);
impl Drop for Attributes {
    fn drop(&mut self) {
        unsafe {
            DeleteProcThreadAttributeList(self.0);
        }
    }
}

fn sid() -> Result<Sid, String> {
    let mut p = null_mut();
    let code = unsafe {
        DeriveAppContainerSidFromAppContainerName(
            wide("ASpezio.Proverka.Subject.v1").as_ptr(),
            &mut p,
        )
    };
    if code != 0 || p.is_null() {
        return Err(format!("Не удалось получить SID AppContainer ({code})"));
    }
    Ok(Sid(p))
}

/// Создаём разрешение на пустую папку до создания файлов. Исполняемая среда
/// доступна на чтение, запись нужна только внутри временной папки проверки.
pub fn grant(dir: &Path, write: bool) -> Result<(), String> {
    let sid = sid()?;
    let mut s = null_mut();
    let id = unsafe {
        if ConvertSidToStringSidW(sid.0, &mut s) == 0 {
            return Err(fail("SID"));
        }
        let mut len = 0;
        while *s.add(len) != 0 {
            len += 1
        }
        let id = String::from_utf16_lossy(std::slice::from_raw_parts(s, len));
        LocalFree(s.cast());
        id
    };
    let rights = if write { "M" } else { "RX" };
    let root = std::env::var_os("SystemRoot").ok_or("Не найдена папка Windows")?;
    let icacls = |action: &str, rights: &str| -> Result<(), String> {
        let out = Command::new(Path::new(&root).join("System32/icacls.exe"))
            .arg(dir)
            .arg(action)
            .arg(rights)
            .creation_flags(0x08000000)
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(
                "Не удалось ограничить доступ к папке Python. Нужен диск с поддержкой ACL.".into(),
            );
        }
        Ok(())
    };
    icacls("/grant:r", &format!("*{id}:(OI)(CI){rights}"))?;
    if write {
        // Метка низкого уровня только на временной папке, до создания её содержимого.
        icacls("/setintegritylevel", "(OI)(CI)L")?;
    }
    Ok(())
}

pub fn run(exe: &Path, dir: &Path, ms: u32) -> Result<(), String> {
    let sid = sid()?;
    let root = std::env::var_os("SystemRoot").ok_or("Не найдена папка Windows")?;
    let mut env = Vec::new();
    // Новый блок окружения из разрешённого списка. Ключи, прокси и PATH не наследуются.
    for (name, value) in [
        ("PYTEST_DISABLE_PLUGIN_AUTOLOAD", OsStr::new("1")),
        ("SystemRoot", &root),
        ("TEMP", dir.as_os_str()),
        ("TMP", dir.as_os_str()),
    ] {
        env.extend(format!("{name}=").encode_utf16());
        env.extend(wide(value));
    }
    env.push(0);
    let mut cmd = wide("python.exe -I -B -X utf8 runner.py");
    // Указатели принадлежат локальным переменным и живут до возврата CreateProcessW.
    unsafe {
        let mut size = 0;
        InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut size);
        if size == 0 {
            return Err(fail("размер списка атрибутов"));
        }
        let mut storage = vec![0usize; size.div_ceil(size_of::<usize>())];
        let ptr = storage.as_mut_ptr().cast();
        if InitializeProcThreadAttributeList(ptr, 1, 0, &mut size) == 0 {
            return Err(fail("атрибуты"));
        }
        let attrs = Attributes(ptr);
        let mut caps = SecurityCapabilities {
            sid: sid.0,
            caps: null_mut(),
            count: 0,
            reserved: 0,
        };
        if UpdateProcThreadAttribute(
            attrs.0,
            0,
            0x20009,
            (&mut caps as *mut SecurityCapabilities).cast(),
            size_of::<SecurityCapabilities>(),
            null_mut(),
            null_mut(),
        ) == 0
        {
            return Err(fail("AppContainer"));
        }
        let job = CreateJobObjectW(null_mut(), null());
        if job.is_null() {
            return Err(fail("Job Object"));
        }
        let job = Handle(job);
        let mut limits: Limits = zeroed();
        limits.basic.flags = 0x2000 | 0x8 | 0x100; // завершение при закрытии, один процесс, лимит памяти
        limits.basic.active = 1;
        limits.process_memory = 384 << 20;
        if SetInformationJobObject(
            job.0,
            9,
            (&mut limits as *mut Limits).cast(),
            size_of::<Limits>() as u32,
        ) == 0
        {
            return Err(fail("лимиты"));
        }
        let mut si: StartupEx = zeroed();
        si.cb = size_of::<StartupEx>() as u32;
        si.attrs = attrs.0;
        let mut pi: ProcessInfo = zeroed();
        let flags = 0x08000000 | 0x80000 | 0x400 | 4;
        if CreateProcessW(
            wide(exe).as_ptr(),
            cmd.as_mut_ptr(),
            null_mut(),
            null_mut(),
            0,
            flags,
            env.as_mut_ptr().cast(),
            wide(dir).as_ptr(),
            &mut si,
            &mut pi,
        ) == 0
        {
            return Err(fail("создание процесса"));
        }
        let proc = Handle(pi.process);
        let thread = Handle(pi.thread);
        if AssignProcessToJobObject(job.0, proc.0) == 0 || ResumeThread(thread.0) == u32::MAX {
            let error = fail("запуск");
            TerminateProcess(proc.0, 1);
            return Err(error);
        }
        let wait = WaitForSingleObject(proc.0, ms);
        if wait != 0 {
            TerminateProcess(proc.0, 1);
            WaitForSingleObject(proc.0, 1000);
            return Err(if wait == 258 {
                format!("Превышено время проверки ({} с)", ms / 1000)
            } else {
                fail("ожидание")
            });
        }
        let mut code = 0;
        if GetExitCodeProcess(proc.0, &mut code) == 0 || code != 0 {
            return Err(format!("Среда завершилась без результата ({code})"));
        }
    }
    Ok(())
}
