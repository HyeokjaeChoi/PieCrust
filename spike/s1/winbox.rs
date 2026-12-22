//! Throwaway S1 launcher and probe, std only. `rustc -O --edition 2021 winbox.rs`
//!
//!   run <none|ac=NAME|wr=SID|restricted=SID> <job|nojob> <cwd> <child args...>
//!   probe <report> <write=PATH|read=PATH|tcp=ADDR|pipe=NAME|via=PORT,NAME>...
//!   ac <name> | psec | listen <port> <log> | pipesrv <name> <sddl> <log>
//!   forward <port> <pipe> | spawn-hb <file> | heartbeat <file>
#![allow(non_snake_case, clippy::too_many_arguments)]
use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::windows::io::{FromRawHandle, IntoRawHandle};
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::ptr::{null, null_mut};
use std::time::Duration;

type H = *mut c_void;
type Sid = *mut c_void;

#[repr(C)]
struct StartupInfoEx {
    cb: u32,
    reserved: *mut u16,
    desktop: *mut u16,
    title: *mut u16,
    dims: [u32; 7],
    flags: u32,
    show: u16,
    cb_reserved2: u16,
    reserved2: *mut u8,
    std_in: H,
    std_out: H,
    std_err: H,
    attributes: *mut c_void,
}
#[repr(C)]
struct ProcessInfo {
    process: H,
    thread: H,
    pid: u32,
    tid: u32,
}
#[repr(C)]
struct SecurityCapabilities {
    sid: Sid,
    capabilities: *mut c_void,
    count: u32,
    reserved: u32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct SidAndAttributes {
    sid: Sid,
    attributes: u32,
}
#[repr(C)]
struct SecurityAttributes {
    length: u32,
    descriptor: *mut c_void,
    inherit: i32,
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateProcessW(app: *const u16, cmd: *mut u16, pa: *const c_void, ta: *const c_void, inherit: i32, flags: u32, env: *const c_void, cwd: *const u16, si: *mut StartupInfoEx, pi: *mut ProcessInfo) -> i32;
    fn ResumeThread(thread: H) -> u32;
    fn WaitForSingleObject(h: H, ms: u32) -> u32;
    fn GetExitCodeProcess(h: H, code: *mut u32) -> i32;
    fn CreateJobObjectW(sa: *const c_void, name: *const u16) -> H;
    fn SetInformationJobObject(job: H, class: i32, info: *const c_void, len: u32) -> i32;
    fn AssignProcessToJobObject(job: H, process: H) -> i32;
    fn GetStdHandle(id: u32) -> H;
    fn SetHandleInformation(h: H, mask: u32, flags: u32) -> i32;
    fn InitializeProcThreadAttributeList(list: *mut c_void, count: u32, flags: u32, size: *mut usize) -> i32;
    fn UpdateProcThreadAttribute(list: *mut c_void, flags: u32, attribute: usize, value: *const c_void, size: usize, prev: *mut c_void, ret: *mut usize) -> i32;
    fn GetCurrentProcess() -> H;
    fn CreateNamedPipeW(name: *const u16, open: u32, mode: u32, instances: u32, out: u32, inp: u32, timeout: u32, sa: *const SecurityAttributes) -> H;
    fn ConnectNamedPipe(pipe: H, overlapped: *mut c_void) -> i32;
    fn DisconnectNamedPipe(pipe: H) -> i32;
    fn LoadLibraryExW(name: *const u16, file: H, flags: u32) -> H;
    fn GetProcAddress(module: H, name: *const u8) -> *const c_void;
}
#[link(name = "advapi32")]
extern "system" {
    fn OpenProcessToken(process: H, access: u32, token: *mut H) -> i32;
    fn GetTokenInformation(token: H, class: i32, info: *mut c_void, len: u32, ret: *mut u32) -> i32;
    fn SetTokenInformation(token: H, class: i32, info: *const c_void, len: u32) -> i32;
    fn CreateRestrictedToken(token: H, flags: u32, n_disable: u32, disable: *const SidAndAttributes, n_priv: u32, privs: *const c_void, n_restrict: u32, restrict: *const SidAndAttributes, new: *mut H) -> i32;
    fn CreateProcessAsUserW(token: H, app: *const u16, cmd: *mut u16, pa: *const c_void, ta: *const c_void, inherit: i32, flags: u32, env: *const c_void, cwd: *const u16, si: *mut StartupInfoEx, pi: *mut ProcessInfo) -> i32;
    fn ConvertStringSidToSidW(s: *const u16, sid: *mut Sid) -> i32;
    fn ConvertSidToStringSidW(sid: Sid, s: *mut *const u16) -> i32;
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(s: *const u16, revision: u32, sd: *mut *mut c_void, len: *mut u32) -> i32;
    fn GetSecurityDescriptorDacl(sd: *mut c_void, present: *mut i32, dacl: *mut *mut c_void, defaulted: *mut i32) -> i32;
}
#[link(name = "userenv")]
extern "system" {
    fn CreateAppContainerProfile(name: *const u16, display: *const u16, desc: *const u16, caps: *const c_void, n: u32, sid: *mut Sid) -> i32;
    fn DeriveAppContainerSidFromAppContainerName(name: *const u16, sid: *mut Sid) -> i32;
}

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn win(ok: bool, what: &str) {
    if !ok {
        panic!("{what}: {}", std::io::Error::last_os_error());
    }
}
fn sid(s: &str) -> Sid {
    let mut p = null_mut();
    win(unsafe { ConvertStringSidToSidW(w(s).as_ptr(), &mut p) } != 0, "ConvertStringSidToSidW");
    p
}
fn sddl(s: &str) -> *mut c_void {
    let mut p = null_mut();
    win(unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(w(s).as_ptr(), 1, &mut p, null_mut()) } != 0, "SDDL");
    p
}

fn appcontainer_sid(name: &str) -> Sid {
    let (n, mut s) = (w(name), null_mut());
    let hr = unsafe { CreateAppContainerProfile(n.as_ptr(), n.as_ptr(), n.as_ptr(), null(), 0, &mut s) };
    if hr != 0 {
        eprintln!("CreateAppContainerProfile hr=0x{hr:08x} (0x800700b7 = already exists)");
        let hr = unsafe { DeriveAppContainerSidFromAppContainerName(n.as_ptr(), &mut s) };
        assert_eq!(hr, 0, "DeriveAppContainerSid");
    }
    s
}

/// `write_only`: WRITE_RESTRICTED (reads keep the user's normal rights).
fn restricted_token(cap: &str, write_only: bool) -> H {
    unsafe {
        let mut token = null_mut();
        win(OpenProcessToken(GetCurrentProcess(), 0x1 | 0x2 | 0x8 | 0x80 | 0x100, &mut token) != 0, "OpenProcessToken");
        let mut buf = vec![0u64; 1024];
        let mut len = 0;
        win(GetTokenInformation(token, 2, buf.as_mut_ptr().cast(), 8192, &mut len) != 0, "TokenGroups");
        let count = *(buf.as_ptr() as *const u32) as usize;
        let groups = std::slice::from_raw_parts(buf.as_ptr().add(1) as *const SidAndAttributes, count);
        let mut restrict = vec![SidAndAttributes { sid: sid(cap), attributes: 0 }, SidAndAttributes { sid: sid("S-1-1-0"), attributes: 0 }];
        if let Some(logon) = groups.iter().find(|g| g.attributes & 0xC000_0000 == 0xC000_0000) {
            restrict.push(SidAndAttributes { sid: logon.sid, attributes: 0 });
        }
        if !write_only {
            for s in ["S-1-5-32-545", "S-1-5-12"] {
                restrict.push(SidAndAttributes { sid: sid(s), attributes: 0 });
            }
        }
        // DISABLE_MAX_PRIVILEGE | LUA_TOKEN | WRITE_RESTRICTED
        let flags = 0x1 | 0x4 | if write_only { 0x8 } else { 0 };
        let mut new = null_mut();
        win(CreateRestrictedToken(token, flags, 0, null(), 0, null(), restrict.len() as u32, restrict.as_ptr(), &mut new) != 0, "CreateRestrictedToken");
        let (mut present, mut dacl, mut def) = (0, null_mut(), 0);
        GetSecurityDescriptorDacl(sddl("D:(A;;GA;;;WD)"), &mut present, &mut dacl, &mut def);
        win(SetTokenInformation(new, 6, (&dacl as *const *mut c_void).cast(), 8) != 0, "TokenDefaultDacl");
        new
    }
}

fn run(mode: &str, job: bool, cwd: &str, child: &[String]) -> u32 {
    let exe = std::env::current_exe().unwrap();
    let mut cmd = format!("\"{}\"", exe.display());
    for a in child {
        cmd.push_str(&format!(" \"{a}\""));
    }
    let mut cmd = w(&cmd);
    let (kind, arg) = mode.split_once('=').unwrap_or((mode, ""));
    unsafe {
        let mut si: StartupInfoEx = std::mem::zeroed();
        si.cb = 104; // sizeof(STARTUPINFOW)
        si.flags = 0x100; // STARTF_USESTDHANDLES
        si.std_in = GetStdHandle(-10i32 as u32);
        si.std_out = GetStdHandle(-11i32 as u32);
        si.std_err = GetStdHandle(-12i32 as u32);
        for h in [si.std_in, si.std_out, si.std_err] {
            SetHandleInformation(h, 1, 1);
        }
        let mut flags = 0x4 | 0x0800_0000; // CREATE_SUSPENDED | CREATE_NO_WINDOW
        let mut attributes = vec![0u64; 64];
        let caps;
        if kind == "ac" {
            caps = SecurityCapabilities { sid: appcontainer_sid(arg), capabilities: null_mut(), count: 0, reserved: 0 };
            let mut size = 512;
            win(InitializeProcThreadAttributeList(attributes.as_mut_ptr().cast(), 1, 0, &mut size) != 0, "InitializeProcThreadAttributeList");
            win(UpdateProcThreadAttribute(attributes.as_mut_ptr().cast(), 0, 0x20009, (&caps as *const SecurityCapabilities).cast(), std::mem::size_of::<SecurityCapabilities>(), null_mut(), null_mut()) != 0, "SECURITY_CAPABILITIES");
            si.cb = std::mem::size_of::<StartupInfoEx>() as u32;
            si.attributes = attributes.as_mut_ptr().cast();
            flags |= 0x0008_0000; // EXTENDED_STARTUPINFO_PRESENT
        }
        let mut pi: ProcessInfo = std::mem::zeroed();
        let cwd = w(cwd);
        let ok = match kind {
            "wr" | "restricted" => CreateProcessAsUserW(restricted_token(arg, kind == "wr"), null(), cmd.as_mut_ptr(), null(), null(), 1, flags, null(), cwd.as_ptr(), &mut si, &mut pi),
            _ => CreateProcessW(null(), cmd.as_mut_ptr(), null(), null(), 1, flags, null(), cwd.as_ptr(), &mut si, &mut pi),
        };
        win(ok != 0, "CreateProcess");
        if job {
            let h = CreateJobObjectW(null(), null());
            let mut info = [0u64; 18]; // JOBOBJECT_EXTENDED_LIMIT_INFORMATION
            info[2] = 0x2000; // LimitFlags = KILL_ON_JOB_CLOSE
            win(SetInformationJobObject(h, 9, info.as_ptr().cast(), 144) != 0, "SetInformationJobObject");
            win(AssignProcessToJobObject(h, pi.process) != 0, "AssignProcessToJobObject");
            // h is never closed: it dies with this launcher, which is the point.
        }
        ResumeThread(pi.thread);
        WaitForSingleObject(pi.process, u32::MAX);
        let mut code = 0;
        GetExitCodeProcess(pi.process, &mut code);
        code
    }
}

fn self_command(args: &[&str]) -> Command {
    let mut c = Command::new(std::env::current_exe().unwrap());
    c.args(args); // handles are inherited: an AppContainer cannot open NUL, so no Stdio::null()
    c
}

fn exchange(mut s: impl Read + Write, tag: &str) -> std::io::Result<String> {
    s.write_all(format!("{tag}\n").as_bytes())?;
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line)?;
    Ok(line.trim().to_string())
}
fn tcp(addr: &str, tag: &str) -> std::io::Result<String> {
    let s = TcpStream::connect_timeout(&addr.parse().unwrap(), Duration::from_secs(3))?;
    s.set_read_timeout(Some(Duration::from_secs(3)))?;
    exchange(s, tag)
}
fn open_pipe(name: &str) -> std::io::Result<File> {
    OpenOptions::new().read(true).write(true).open(format!(r"\\.\pipe\{name}"))
}

fn probe(report: &str, actions: &[String]) {
    let mut out = OpenOptions::new().create(true).append(true).open(report).ok();
    for action in actions {
        let (op, arg) = action.split_once('=').unwrap();
        let tag = format!("tag-{op}-{arg}");
        let r: std::io::Result<String> = match op {
            "write" => std::fs::write(arg, "x").map(|_| String::new()),
            "read" => std::fs::read_to_string(arg).map(|s| s.trim().to_string()),
            "tcp" => tcp(arg, &tag),
            "pipe" => open_pipe(arg).and_then(|p| exchange(p, &tag)),
            // a forwarder in a second process of the same sandbox, reached over loopback
            "via" => {
                let (port, pipe) = arg.split_once(',').unwrap();
                self_command(&["forward", port, pipe]).spawn().and_then(|mut f| {
                    std::thread::sleep(Duration::from_secs(1));
                    let r = tcp(&format!("127.0.0.1:{port}"), &tag);
                    let _ = f.kill();
                    r
                })
            }
            _ => panic!("unknown action"),
        };
        let line = match r {
            Ok(v) => format!("{action} ok {v}"),
            Err(e) => format!("{action} DENIED {}", e.raw_os_error().map_or(e.to_string(), |c| format!("os={c}"))),
        };
        println!("probe {line}");
        if let Some(f) = out.as_mut() {
            let _ = writeln!(f, "{line}");
        }
    }
}

fn append(path: &str, line: &str) {
    let mut f = OpenOptions::new().create(true).append(true).open(path).unwrap();
    writeln!(f, "{line}").unwrap();
}

fn psec() {
    unsafe {
        let m = LoadLibraryExW(w("processmodel.dll").as_ptr(), null_mut(), 0x800);
        if m.is_null() {
            println!("psec: processmodel.dll not loadable: {}", std::io::Error::last_os_error());
            return;
        }
        for name in ["CreateProcessSecurityEnvironment", "IsProcessSecurityEnvironmentVersionSupported", "QueryProcessSecurityEnvironmentSupport", "Experimental_CreateProcessInSandbox"] {
            let p = GetProcAddress(m, format!("{name}\0").as_ptr());
            println!("psec: export {name} present={}", !p.is_null());
        }
        let p = GetProcAddress(m, b"IsProcessSecurityEnvironmentVersionSupported\0".as_ptr());
        if !p.is_null() {
            let f: extern "system" fn(u32, *mut u8, *mut u32) -> i32 = std::mem::transmute(p);
            let (mut available, mut minor) = (0u8, 0u32);
            let hr = f(1, &mut available, &mut minor);
            println!("psec: version 1 hr=0x{hr:08x} available={available} minor={minor}");
        }
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    match a[0].as_str() {
        "run" => std::process::exit(run(&a[1], a[2] == "job", &a[3], &a[4..]) as i32),
        "probe" => probe(&a[1], &a[2..]),
        "psec" => psec(),
        "ac" => unsafe {
            let mut s = null();
            win(ConvertSidToStringSidW(appcontainer_sid(&a[1]), &mut s) != 0, "ConvertSidToStringSidW");
            let len = (0..).take_while(|&i| *s.add(i) != 0).count();
            println!("{}", String::from_utf16_lossy(std::slice::from_raw_parts(s, len)));
        },
        "listen" => {
            for s in TcpListener::bind(format!("127.0.0.1:{}", a[1])).unwrap().incoming().flatten() {
                let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
                let mut line = String::new();
                if BufReader::new(&s).read_line(&mut line).is_ok() {
                    append(&a[2], line.trim());
                    let _ = (&s).write_all(b"pong\n");
                }
            }
        }
        "pipesrv" => {
            let sa = SecurityAttributes { length: std::mem::size_of::<SecurityAttributes>() as u32, descriptor: sddl(&a[2]), inherit: 0 };
            let name = w(&format!(r"\\.\pipe\{}", a[1]));
            loop {
                let h = unsafe { CreateNamedPipeW(name.as_ptr(), 3, 0, 255, 4096, 4096, 0, &sa) };
                win(h as isize != -1, "CreateNamedPipeW");
                unsafe { ConnectNamedPipe(h, null_mut()) };
                let file = unsafe { File::from_raw_handle(h) };
                let mut line = String::new();
                if BufReader::new(&file).read_line(&mut line).is_ok() {
                    append(&a[3], line.trim());
                    let _ = (&file).write_all(b"pong\n");
                    let _ = file.sync_all();
                }
                unsafe { DisconnectNamedPipe(h) };
                drop(unsafe { File::from_raw_handle(file.into_raw_handle()) });
            }
        }
        "forward" => {
            for c in TcpListener::bind(format!("127.0.0.1:{}", a[1])).unwrap().incoming().flatten() {
                let mut line = String::new();
                if BufReader::new(&c).read_line(&mut line).is_ok() {
                    match open_pipe(&a[2]).and_then(|p| exchange(p, &format!("forwarded {}", line.trim()))) {
                        Ok(reply) => drop((&c).write_all(format!("{reply}\n").as_bytes())),
                        Err(e) => eprintln!("forward: pipe: {e}"),
                    }
                }
            }
        }
        "spawn-hb" => {
            const DETACHED_GROUP: u32 = 0x8 | 0x200;
            let away = self_command(&["heartbeat", &a[1]]).creation_flags(DETACHED_GROUP | 0x0100_0000).spawn();
            let note = match away {
                Ok(_) => "breakaway: spawned with CREATE_BREAKAWAY_FROM_JOB".to_string(),
                Err(e) => {
                    self_command(&["heartbeat", &a[1]]).creation_flags(DETACHED_GROUP).spawn().unwrap();
                    format!("breakaway: refused ({e}), spawned detached inside")
                }
            };
            append(&format!("{}.note", a[1]), &note);
            std::thread::sleep(Duration::from_secs(60));
        }
        "heartbeat" => {
            for i in 0..300 {
                append(&a[1], &format!("{} {i}", std::process::id()));
                std::thread::sleep(Duration::from_millis(200));
            }
        }
        other => panic!("unknown command {other}"),
    }
}
