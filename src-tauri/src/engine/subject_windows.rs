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
    fn SetHandleInformation(handle: Ptr, mask: u32, flags: u32) -> i32;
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
    fn CreateAppContainerProfile(
        name: *const u16,
        display: *const u16,
        description: *const u16,
        capabilities: Ptr,
        count: u32,
        sid: *mut Ptr,
    ) -> i32;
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

fn sid(worker: bool) -> Result<Sid, String> {
    let mut p = null_mut();
    // Для первого запуска под новым пользователем нужен и профиль, и его SID.
    let name = wide(if worker {
        "ASpezio.Proverka.Solution.v1"
    } else {
        "ASpezio.Proverka.Subject.v1"
    });
    let display = wide("Проверка заданий — Python");
    let code = unsafe {
        let hr = CreateAppContainerProfile(
            name.as_ptr(),
            display.as_ptr(),
            display.as_ptr(),
            null_mut(),
            0,
            &mut p,
        );
        if hr as u32 == 0x800700B7 {
            // HRESULT_FROM_WIN32(ERROR_ALREADY_EXISTS)
            DeriveAppContainerSidFromAppContainerName(name.as_ptr(), &mut p)
        } else {
            hr
        }
    };
    if code != 0 || p.is_null() {
        return Err(format!("Не удалось получить SID AppContainer ({code})"));
    }
    Ok(Sid(p))
}

/// Создаём разрешение на пустую папку до создания файлов. Исполняемая среда
/// доступна на чтение, запись нужна только внутри временной папки проверки.
pub fn grant(dir: &Path, write: bool) -> Result<(), String> {
    acl(dir, false, "/grant:r", if write { "M" } else { "RX" })?;
    if write {
        acl(dir, true, "/deny", "F")
    } else {
        grant_worker(dir)
    }
}

pub fn grant_worker(dir: &Path) -> Result<(), String> {
    acl(dir, true, "/grant:r", "RX")
}

fn acl(dir: &Path, worker: bool, action: &str, rights: &str) -> Result<(), String> {
    let sid = sid(worker)?;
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
    icacls(action, &format!("*{id}:(OI)(CI){rights}"))?;
    if rights == "M" {
        // Метка низкого уровня только на временной папке, до создания её содержимого.
        icacls("/setintegritylevel", "(OI)(CI)L")?;
    }
    Ok(())
}

// Для каждого процесса свой Job Object с лимитом в один процесс. Закрытие
// последнего дескриптора завершает и зависший процесс при любом раннем выходе.
struct Child {
    process: Handle,
    _job: Handle,
}

type Streams = (std::io::PipeReader, std::io::PipeWriter);

pub fn run(exe: &Path, dir: &Path, solution: Option<&Path>) -> Result<(), String> {
    run_isolated(exe, dir, solution).map_err(|e| format!("{e} (файл: {})", exe.display()))
}

fn run_isolated(exe: &Path, dir: &Path, solution: Option<&Path>) -> Result<(), String> {
    let start = std::time::Instant::now();
    let (worker, streams, ms) = if let Some(student) = solution {
        let (requests, send) = std::io::pipe().map_err(|e| e.to_string())?;
        let (replies, respond) = std::io::pipe().map_err(|e| e.to_string())?;
        let worker = spawn(exe, student, true, Some((requests, respond)))?;
        (Some(worker), Some((replies, send)), 3000u32)
    } else {
        (None, None, 15000u32)
    };
    let teacher = spawn(exe, dir, false, streams)?;
    let remaining = ms.saturating_sub(start.elapsed().as_millis() as u32);
    let status = unsafe { WaitForSingleObject(teacher.process.0, remaining) };
    if status != 0 {
        return Err(if status == 258 {
            format!("Превышено время проверки ({} с)", ms / 1000)
        } else {
            fail("ожидание")
        });
    }
    drop(worker);
    let mut code = 0;
    if unsafe { GetExitCodeProcess(teacher.process.0, &mut code) } == 0 || code != 0 {
        // Только для запуска без студенческого кода. Не выводим содержимое тестов.
        let mut message = format!("Среда завершилась без результата ({code})");
        if solution.is_none() {
            if let Ok(log) = std::fs::read_to_string(dir.join("startup.log")) {
                if let Some(line) = log.lines().rev().find(|line| !line.trim().is_empty()) {
                    message.push_str(&format!(": {}", line.chars().take(500).collect::<String>()));
                }
            }
        }
        return Err(message);
    }
    Ok(())
}

fn spawn(exe: &Path, dir: &Path, worker: bool, streams: Option<Streams>) -> Result<Child, String> {
    use std::os::windows::io::AsRawHandle;
    if !exe.is_absolute() || !exe.is_file() {
        return Err("Не найден исполняемый файл Python".into());
    }
    let sid = sid(worker)?;
    let root = std::env::var_os("SystemRoot").ok_or("Не найдена папка Windows")?;
    // При создании AppContainer Windows вычисляет каталоги профиля из блока
    // окружения дочернего процесса. Без них CreateProcessW возвращает ERROR_ENVVAR_NOT_FOUND.
    // Ключи, прокси и пользовательский PATH в блок не копируем.
    let mut env = Vec::new();
    let mut add = |name: &str, value: &OsStr| {
        env.extend(format!("{name}=").encode_utf16());
        env.extend(wide(value));
    };
    for name in ["APPDATA", "LOCALAPPDATA"] {
        add(
            name,
            &std::env::var_os(name).ok_or_else(|| format!("Не задан путь {name}"))?,
        );
    }
    add("PYTEST_DISABLE_PLUGIN_AUTOLOAD", OsStr::new("1"));
    add("SystemRoot", &root);
    add("TEMP", dir.as_os_str());
    add("TMP", dir.as_os_str());
    add(
        "USERPROFILE",
        &std::env::var_os("USERPROFILE").ok_or("Не задан путь USERPROFILE")?,
    );
    add("windir", &root);
    env.push(0);
    let mut command = std::ffi::OsString::from("\"");
    command.push(exe);
    command.push("\" -I -B -X utf8 runner.py");
    if worker {
        command.push(" --worker");
    }
    let mut cmd = wide(command);
    let application = wide(exe);
    let working_dir = wide(dir);
    // Указатели принадлежат локальным переменным и живут до возврата CreateProcessW.
    unsafe {
        let n = 2;
        let mut size = 0;
        InitializeProcThreadAttributeList(null_mut(), n, 0, &mut size);
        if size == 0 {
            return Err(fail("размер списка атрибутов"));
        }
        let mut storage = vec![0usize; size.div_ceil(size_of::<usize>())];
        let ptr = storage.as_mut_ptr().cast();
        if InitializeProcThreadAttributeList(ptr, n, 0, &mut size) == 0 {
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
        // Обмен JSON идёт только по stdin/stdout. Сообщения загрузчика Python
        // в stderr не должны превращаться в ответы воркера или запросы тестов.
        // Остальные дескрипторы, в частности файл результата, не наследуются.
        let (input, output);
        let null = || std::fs::OpenOptions::new().write(true).open("NUL");
        let errors = if streams.is_none() || cfg!(test) {
            std::fs::File::create(dir.join("startup.log"))
        } else {
            null()
        }
        .map_err(|e| e.to_string())?;
        let (read, write) = if let Some((reader, writer)) = &streams {
            (reader.as_raw_handle(), writer.as_raw_handle())
        } else {
            input = std::fs::File::open("NUL").map_err(|e| e.to_string())?;
            output = null().map_err(|e| e.to_string())?;
            (input.as_raw_handle(), output.as_raw_handle())
        };
        let mut handles = [read, write, errors.as_raw_handle()];
        for handle in handles {
            if SetHandleInformation(handle, 1, 1) == 0 {
                return Err(fail("наследование канала"));
            }
        }
        if UpdateProcThreadAttribute(
            attrs.0,
            0,
            0x20002,
            handles.as_mut_ptr().cast(),
            std::mem::size_of_val(&handles),
            null_mut(),
            null_mut(),
        ) == 0
        {
            return Err(fail("список каналов"));
        }
        si.flags = 0x100; // STARTF_USESTDHANDLES
        si.input = handles[0];
        si.output = handles[1];
        si.error = handles[2];
        let mut pi: ProcessInfo = zeroed();
        let flags = 0x08000000 | 0x80000 | 0x400 | 4;
        if CreateProcessW(
            application.as_ptr(),
            cmd.as_mut_ptr(),
            null_mut(),
            null_mut(),
            1,
            flags,
            env.as_mut_ptr().cast(),
            working_dir.as_ptr(),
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
        Ok(Child {
            process: proc,
            _job: job,
        })
    }
}
