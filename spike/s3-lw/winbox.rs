//! Throwaway S3 launcher, relay end and probes for Windows. std only: `rustc -O --edition 2021 winbox.rs`
//!   run <none|ac=NAME[,capability...]> <job|nojob> <cwd> <exe> <args...>   stdio passes through, only those three handles are inherited
//!   ac <name> | delac <name> | acl <path> <sid> <hexmask> <inherit> [prot] | sddl <path> | nullsddl | nullgrant <sid>
//!   pipeproxy <pipe> <sddl> <tcpport>      host side: named pipe to 127.0.0.1:tcpport
//!   p <probe> <args...>                    prints OK or NO, exit 0 or 1
#![allow(non_snake_case, clippy::too_many_arguments)]
use std::ffi::c_void;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream, UdpSocket};
use std::ptr::{null, null_mut};
use std::time::Duration;
type H = *mut c_void;
type P = *mut c_void;

#[repr(C)]
struct StartupInfoEx { cb: u32, reserved: *mut u16, desktop: *mut u16, title: *mut u16, dims: [u32; 7], flags: u32, show: u16, cb2: u16, r2: *mut u8, h: [H; 3], attributes: P }
#[repr(C)]
struct ProcessInfo { process: H, thread: H, pid: u32, tid: u32 }
#[repr(C)]
struct SecurityCapabilities { sid: P, capabilities: P, count: u32, reserved: u32 }
#[repr(C)]
struct SidAndAttributes { sid: P, attributes: u32 }
#[repr(C)]
struct SecurityAttributes { length: u32, descriptor: P, inherit: i32 }
#[repr(C)]
struct Trustee { multiple: P, op: i32, form: i32, kind: i32, name: P }
#[repr(C)]
struct ExplicitAccess { mask: u32, mode: i32, inherit: u32, trustee: Trustee }
#[repr(C)]
struct Overlapped { internal: usize, high: usize, offset: u64, event: H }

#[link(name = "kernel32")]
extern "system" {
    fn CreateProcessW(app: *const u16, cmd: *mut u16, pa: P, ta: P, inherit: i32, flags: u32, env: P, cwd: *const u16, si: *mut StartupInfoEx, pi: *mut ProcessInfo) -> i32;
    fn ResumeThread(t: H) -> u32;
    fn WaitForSingleObject(h: H, ms: u32) -> u32;
    fn GetExitCodeProcess(h: H, code: *mut u32) -> i32;
    fn CreateJobObjectW(sa: P, name: *const u16) -> H;
    fn SetInformationJobObject(job: H, class: i32, info: P, len: u32) -> i32;
    fn AssignProcessToJobObject(job: H, p: H) -> i32;
    fn GetStdHandle(id: u32) -> H;
    fn SetHandleInformation(h: H, mask: u32, flags: u32) -> i32;
    fn InitializeProcThreadAttributeList(list: P, count: u32, flags: u32, size: *mut usize) -> i32;
    fn UpdateProcThreadAttribute(list: P, flags: u32, attribute: usize, value: P, size: usize, prev: P, ret: P) -> i32;
    fn CreateNamedPipeW(name: *const u16, open: u32, mode: u32, instances: u32, out: u32, inp: u32, timeout: u32, sa: *const SecurityAttributes) -> H;
    fn ConnectNamedPipe(pipe: H, o: *mut Overlapped) -> i32;
    fn DisconnectNamedPipe(pipe: H) -> i32;
    fn CreateEventW(sa: P, manual: i32, init: i32, name: *const u16) -> H;
    fn GetOverlappedResult(h: H, o: *mut Overlapped, n: *mut u32, wait: i32) -> i32;
    fn ReadFile(h: H, b: *mut u8, n: u32, got: *mut u32, o: *mut Overlapped) -> i32;
    fn WriteFile(h: H, b: *const u8, n: u32, got: *mut u32, o: *mut Overlapped) -> i32;
    fn CloseHandle(h: H) -> i32;
    fn GetFinalPathNameByHandleW(f: H, buf: *mut u16, n: u32, flags: u32) -> u32;
    fn CreateFileW(name: *const u16, access: u32, share: u32, sa: P, disp: u32, flags: u32, t: H) -> H;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> H;
    fn TerminateProcess(h: H, code: u32) -> i32;
    fn CreateFileMappingW(h: H, sa: P, prot: u32, hi: u32, lo: u32, name: *const u16) -> H;
    fn GetLastError() -> u32;
    fn GetModuleHandleW(name: *const u16) -> H;
    fn GetProcAddress(m: H, name: *const u8) -> *const c_void;
}
#[link(name = "advapi32")]
extern "system" {
    fn ConvertStringSidToSidW(s: *const u16, sid: *mut P) -> i32;
    fn ConvertSidToStringSidW(sid: P, s: *mut *mut u16) -> i32;
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(s: *const u16, rev: u32, sd: *mut P, len: P) -> i32;
    fn ConvertSecurityDescriptorToStringSecurityDescriptorW(sd: P, rev: u32, info: u32, s: *mut *mut u16, len: P) -> i32;
    fn GetNamedSecurityInfoW(name: *const u16, t: i32, info: u32, o: P, g: P, dacl: *mut P, sacl: P, sd: *mut P) -> u32;
    fn SetNamedSecurityInfoW(name: *mut u16, t: i32, info: u32, o: P, g: P, dacl: P, sacl: P) -> u32;
    fn GetSecurityInfo(h: H, t: i32, info: u32, o: P, g: P, dacl: *mut P, sacl: P, sd: *mut P) -> u32;
    fn SetSecurityInfo(h: H, t: i32, info: u32, o: P, g: P, dacl: P, sacl: P) -> u32;
    fn SetEntriesInAclW(n: u32, e: *const ExplicitAccess, old: P, new: *mut P) -> u32;
    fn CredReadW(target: *const u16, kind: u32, flags: u32, cred: *mut P) -> i32;
}
#[link(name = "userenv")]
extern "system" {
    fn CreateAppContainerProfile(name: *const u16, display: *const u16, desc: *const u16, caps: P, n: u32, sid: *mut P) -> i32;
    fn DeriveAppContainerSidFromAppContainerName(name: *const u16, sid: *mut P) -> i32;
    fn DeleteAppContainerProfile(name: *const u16) -> i32;
}
#[link(name = "user32")]
extern "system" {
    fn OpenClipboard(w: H) -> i32;
    fn FindWindowW(class: *const u16, title: *const u16) -> H;
    fn PostMessageW(w: H, msg: u32, a: usize, b: isize) -> i32;
}

fn w(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }
fn uw(p: *const u16) -> String { unsafe { let n = (0..).take_while(|&i| *p.add(i) != 0).count(); String::from_utf16_lossy(std::slice::from_raw_parts(p, n)) } }
fn last() -> std::io::Error { std::io::Error::last_os_error() }
fn win(ok: bool, what: &str) { if !ok { panic!("{what}: {}", last()); } }
fn sid(s: &str) -> P { let mut p = null_mut(); win(unsafe { ConvertStringSidToSidW(w(s).as_ptr(), &mut p) } != 0, "sid"); p }
fn sddl(s: &str) -> P { let mut p = null_mut(); win(unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(w(s).as_ptr(), 1, &mut p, null_mut()) } != 0, "sddl"); p }
fn show(sd: P) -> String { let mut s = null_mut(); win(unsafe { ConvertSecurityDescriptorToStringSecurityDescriptorW(sd, 1, 4 | 0x10, &mut s, null_mut()) } != 0, "sd to string"); uw(s) }

fn container(name: &str) -> P {
    let (n, mut s) = (w(name), null_mut());
    unsafe {
        if CreateAppContainerProfile(n.as_ptr(), n.as_ptr(), n.as_ptr(), null_mut(), 0, &mut s) != 0 {
            assert_eq!(DeriveAppContainerSidFromAppContainerName(n.as_ptr(), &mut s), 0, "derive sid");
        }
    }
    s
}

/// The capability SID Windows derives from a name, e.g. isolatedWin32-volumeRootMinimal, which C:\\ already grants read-attributes to.
fn capability(name: &str) -> P {
    type F = extern "system" fn(*const u16, *mut *mut P, *mut u32, *mut *mut P, *mut u32) -> i32;
    unsafe {
        let f = GetProcAddress(GetModuleHandleW(w("kernelbase.dll").as_ptr()), b"DeriveCapabilitySidsFromName\0".as_ptr());
        assert!(!f.is_null(), "no DeriveCapabilitySidsFromName");
        let f: F = std::mem::transmute(f);
        let (mut g, mut gn, mut s, mut sn) = (null_mut(), 0, null_mut(), 0);
        win(f(w(name).as_ptr(), &mut g, &mut gn, &mut s, &mut sn) != 0, "DeriveCapabilitySidsFromName");
        *s
    }
}
fn sid_text(s: P) -> String { unsafe { let mut t = null_mut(); win(ConvertSidToStringSidW(s, &mut t) != 0, "sid string"); uw(t) } }

/// The quoting CommandLineToArgvW and the MSVC runtime undo.
fn quote(a: &str) -> String {
    if !a.is_empty() && !a.contains([' ', '\t', '"', '\n']) { return a.into(); }
    let (mut o, mut b) = (String::from("\""), 0);
    for c in a.chars() {
        match c { '\\' => b += 1, '"' => { o.push_str(&"\\".repeat(2 * b + 1)); b = 0 } _ => { o.push_str(&"\\".repeat(b)); b = 0 } }
        if c != '\\' { o.push(c); }
    }
    o.push_str(&"\\".repeat(2 * b)); o.push('"'); o
}

fn run(mode: &str, job: bool, cwd: &str, child: &[String]) -> u32 {
    let mut cmd = w(&child.iter().map(|a| quote(a)).collect::<Vec<_>>().join(" "));
    unsafe {
        let mut si: StartupInfoEx = std::mem::zeroed();
        si.cb = std::mem::size_of::<StartupInfoEx>() as u32;
        si.flags = 0x100;
        si.h = [GetStdHandle(-10i32 as u32), GetStdHandle(-11i32 as u32), GetStdHandle(-12i32 as u32)];
        for h in si.h { SetHandleInformation(h, 1, 1); }
        let mut list = vec![0u64; 64];
        let l: P = list.as_mut_ptr().cast();
        let mut size = 512;
        win(InitializeProcThreadAttributeList(l, 2, 0, &mut size) != 0, "attribute list");
        let mut hs = si.h.to_vec(); hs.dedup();
        win(UpdateProcThreadAttribute(l, 0, 0x20002, hs.as_mut_ptr().cast(), 8 * hs.len(), null_mut(), null_mut()) != 0, "HANDLE_LIST");
        let mut caps = SecurityCapabilities { sid: null_mut(), capabilities: null_mut(), count: 0, reserved: 0 };
        let mut names = mode.strip_prefix("ac=").unwrap_or("").split(',');
        let name = names.next().unwrap();
        let mut list2: Vec<SidAndAttributes> = names.map(|c| SidAndAttributes { sid: capability(c), attributes: 4 }).collect();
        if !name.is_empty() {
            caps.sid = container(name);
            if !list2.is_empty() { caps.capabilities = list2.as_mut_ptr().cast(); caps.count = list2.len() as u32; }
            win(UpdateProcThreadAttribute(l, 0, 0x20009, (&mut caps as *mut SecurityCapabilities).cast(), std::mem::size_of::<SecurityCapabilities>(), null_mut(), null_mut()) != 0, "SECURITY_CAPABILITIES");
        }
        si.attributes = l;
        let mut pi: ProcessInfo = std::mem::zeroed();
        // CREATE_SUSPENDED | CREATE_NO_WINDOW | EXTENDED_STARTUPINFO_PRESENT
        win(CreateProcessW(null(), cmd.as_mut_ptr(), null_mut(), null_mut(), 1, 0x4 | 0x0800_0000 | 0x0008_0000, null_mut(), w(cwd).as_ptr(), &mut si, &mut pi) != 0, "CreateProcess");
        if job {
            let h = CreateJobObjectW(null_mut(), null());
            let mut info = [0u64; 18];
            info[2] = 0x2000; // KILL_ON_JOB_CLOSE; no BREAKAWAY_OK
            win(SetInformationJobObject(h, 9, info.as_mut_ptr().cast(), 144) != 0, "job limits");
            let mut ui = 0xffu32; // every JOB_OBJECT_UILIMIT
            win(SetInformationJobObject(h, 4, (&mut ui as *mut u32).cast(), 4) != 0, "job ui limits");
            win(AssignProcessToJobObject(h, pi.process) != 0, "assign job");
        }
        ResumeThread(pi.thread);
        WaitForSingleObject(pi.process, u32::MAX);
        let mut code = 0;
        GetExitCodeProcess(pi.process, &mut code);
        code
    }
}

fn acl(path: &str, s: &str, mask: u32, inherit: u32, prot: bool) {
    unsafe {
        let (mut dacl, mut sd, mut new) = (null_mut(), null_mut(), null_mut());
        assert_eq!(GetNamedSecurityInfoW(w(path).as_ptr(), 1, 4, null_mut(), null_mut(), &mut dacl, null_mut(), &mut sd), 0, "read acl {path}");
        // mask 0 revokes
        let e = ExplicitAccess { mask, mode: if mask == 0 { 4 } else { 2 }, inherit, trustee: Trustee { multiple: null_mut(), op: 0, form: 0, kind: 0, name: sid(s) } };
        assert_eq!(SetEntriesInAclW(1, &e, dacl, &mut new), 0, "SetEntriesInAcl");
        let r = SetNamedSecurityInfoW(w(path).as_mut_ptr(), 1, 4 | if prot { 0x8000_0000 } else { 0 }, null_mut(), null_mut(), new, null_mut());
        assert_eq!(r, 0, "write acl {path}");
    }
}

fn null_device(grant: Option<&str>) {
    unsafe {
        let h = CreateFileW(w(r"\\.\NUL").as_ptr(), if grant.is_some() { 0x60000 } else { 0x20000 }, 7, null_mut(), 3, 0, null_mut());
        win(h as isize != -1, "open NUL");
        let (mut dacl, mut sd, mut new) = (null_mut(), null_mut(), null_mut());
        assert_eq!(GetSecurityInfo(h, 6, 4, null_mut(), null_mut(), &mut dacl, null_mut(), &mut sd), 0, "GetSecurityInfo");
        println!("NUL {}", show(sd));
        if let Some(s) = grant {
            let e = ExplicitAccess { mask: 0x12019f, mode: 1, inherit: 0, trustee: Trustee { multiple: null_mut(), op: 0, form: 0, kind: 0, name: sid(s) } };
            assert_eq!(SetEntriesInAclW(1, &e, dacl, &mut new), 0, "SetEntriesInAcl");
            assert_eq!(SetSecurityInfo(h, 6, 4, null_mut(), null_mut(), new, null_mut()), 0, "SetSecurityInfo");
        }
    }
}

#[derive(Clone, Copy)]
struct Pipe(H);
unsafe impl Send for Pipe {}
impl Pipe {
    /// One overlapped operation, so a blocked read does not hold up a write on the same handle.
    fn io(self, f: impl FnOnce(H, *mut Overlapped) -> i32) -> std::io::Result<usize> {
        unsafe {
            let mut o: Overlapped = std::mem::zeroed();
            o.event = CreateEventW(null_mut(), 1, 0, null());
            let (mut n, mut r) = (0, f(self.0, &mut o));
            if r == 0 && GetLastError() == 997 { r = 1 }
            if r != 0 { r = GetOverlappedResult(self.0, &mut o, &mut n, 1) } else if GetLastError() == 535 { r = 1 }
            let e = last();
            CloseHandle(o.event);
            if r != 0 { Ok(n as usize) } else { Err(e) }
        }
    }
}
fn pipeproxy(name: &str, sd: &str, port: &str) {
    let sa = SecurityAttributes { length: 24, descriptor: sddl(sd), inherit: 0 };
    let mut first = 0x0008_0000; // FILE_FLAG_FIRST_PIPE_INSTANCE
    loop {
        let h = unsafe { CreateNamedPipeW(w(&format!(r"\\.\pipe\{name}")).as_ptr(), 3 | 0x4000_0000 | first, 0x8, 255, 65536, 65536, 0, &sa) }; // byte mode, PIPE_REJECT_REMOTE_CLIENTS
        win(h as isize != -1, "CreateNamedPipe");
        first = 0;
        let p = Pipe(h);
        if p.io(|h, o| unsafe { ConnectNamedPipe(h, o) }).is_err() { continue; }
        let addr = format!("127.0.0.1:{port}");
        std::thread::spawn(move || {
            let p = p;
            let Ok(t) = TcpStream::connect(addr) else { unsafe { DisconnectNamedPipe(p.0); CloseHandle(p.0) }; return };
            let mut t2 = t.try_clone().unwrap();
            let up = std::thread::spawn(move || {
                let p = p;
                let mut b = [0u8; 65536];
                while let Ok(n) = p.io(|h, o| unsafe { ReadFile(h, b.as_mut_ptr(), 65536, null_mut(), o) }) { if n > 0 && t2.write_all(&b[..n]).is_err() { break } }
                let _ = t2.shutdown(Shutdown::Both);
            });
            let mut t = t;
            let mut b = [0u8; 65536];
            while let Ok(n) = t.read(&mut b) {
                if n == 0 { break }
                let mut k = 0;
                while k < n { match p.io(|h, o| unsafe { WriteFile(h, b[k..].as_ptr(), (n - k) as u32, null_mut(), o) }) { Ok(m) => k += m, Err(_) => break } }
                if k < n { break }
            }
            std::thread::sleep(Duration::from_millis(50)); // let the client drain what was written
            unsafe { DisconnectNamedPipe(p.0) };
            let _ = up.join();
            unsafe { CloseHandle(p.0) };
        });
    }
}

fn out(ok: bool, s: impl std::fmt::Display) -> ! { println!("{} {s}", if ok { "OK" } else { "NO" }); std::process::exit(!ok as i32) }
fn res<T>(r: std::io::Result<T>, f: impl Fn(T) -> String) -> ! { match r { Ok(v) => out(true, f(v)), Err(e) => out(false, e) } }
fn probe(a: &[String]) {
    let arg = |i: usize| a.get(i).map(String::as_str).unwrap_or("");
    let handle = |h: H| if h.is_null() || h as isize == -1 { Err(last()) } else { Ok(h) };
    unsafe {
        match arg(0) {
            "read" => res(std::fs::read_to_string(arg(1)), |s| s.trim().chars().take(60).collect()),
            "write" => res(std::fs::write(arg(1), "x"), |_| "written".into()),
            "stat" => res(std::fs::symlink_metadata(arg(1)), |m| format!("{} bytes", m.len())),
            "list" => res(std::fs::read_dir(arg(1)), |d| format!("{} entries", d.count())),
            "tcp" => res(TcpStream::connect_timeout(&arg(1).parse().unwrap(), Duration::from_secs(4)), |_| "connected".into()),
            "udp" => { // a DNS query for example.com
                let r = UdpSocket::bind("0.0.0.0:0").and_then(|s| { s.set_read_timeout(Some(Duration::from_secs(3)))?; s.send_to(b"\x12\x34\x01\x00\x00\x01\x00\x00\x00\x00\x00\x00\x07example\x03com\x00\x00\x01\x00\x01", arg(1))?; s.recv(&mut [0; 512]) });
                res(r, |n| format!("reply {n} bytes")) }
            "udpsend" => res(UdpSocket::bind("0.0.0.0:0").and_then(|s| s.send_to(arg(2).as_bytes(), arg(1))), |_| "sent".into()),
            "dns" => { use std::net::ToSocketAddrs; res((arg(1), 443).to_socket_addrs(), |a| format!("{} addresses", a.count())) }
            "listen" => { // listen <addr> <seconds>: answers every connection with "inside"
                let l = TcpListener::bind(arg(1)); let l = match l { Ok(l) => l, Err(e) => out(false, e) };
                println!("OK listening"); let secs: u64 = arg(2).parse().unwrap_or(0);
                std::thread::spawn(move || for mut c in l.incoming().flatten() { let _ = c.write_all(b"inside\n"); });
                std::thread::sleep(Duration::from_secs(secs)); }
            "hear" => { let r = TcpStream::connect_timeout(&arg(1).parse().unwrap(), Duration::from_secs(4)).and_then(|mut c| { let mut s = String::new(); c.set_read_timeout(Some(Duration::from_secs(3)))?; c.read_to_string(&mut s)?; Ok(s) }); res(r, |s| s.trim().into()) }
            "pipe" => res(handle(CreateFileW(w(arg(1)).as_ptr(), 0xC000_0000, 0, null_mut(), 3, 0, null_mut())), |_| "opened".into()),
            "pipes" => res(std::fs::read_dir(r"\\.\pipe\"), |d| format!("{} pipe names visible", d.count())),
            "mkpipe" => res(handle(CreateNamedPipeW(w(arg(1)).as_ptr(), 3, 0, 1, 512, 512, 0, null())), |_| "created".into()),
            "final" => { // final <dos|nt> <folder>: what realpath.native and git's getcwd ask
                let h = CreateFileW(w(arg(2)).as_ptr(), 0x80, 7, null_mut(), 3, 0x0200_0000, null_mut());
                let mut b = [0u16; 600]; let n = GetFinalPathNameByHandleW(h, b.as_mut_ptr(), 600, if arg(1) == "nt" { 2 } else { 0 });
                res(if n == 0 { Err(std::io::Error::last_os_error()) } else { Ok(n) }, |_| "resolved".into())
            }
            "nul" => res(handle(CreateFileW(w("NUL").as_ptr(), 0xC000_0000, 3, null_mut(), 3, 0, null_mut())), |_| "opened".into()),
            "section" => res(handle(CreateFileMappingW(-1isize as H, null_mut(), 4, 0, 4096, w(arg(1)).as_ptr())), |_| "created".into()),
            "proc" => res(handle(OpenProcess(0x410, 0, arg(1).parse().unwrap())), |_| "opened for reading memory (holds the environment)".into()),
            "duph" => res(handle(OpenProcess(0x40, 0, arg(1).parse().unwrap())), |_| "opened for duplicating handles".into()),
            "kill" => res(handle(OpenProcess(1, 0, arg(1).parse().unwrap())), |h| { TerminateProcess(h, 9); "terminated".into() }),
            "cred" => { let mut c = null_mut(); if CredReadW(w(arg(1)).as_ptr(), 1, 0, &mut c) != 0 { out(true, "credential read") } else { out(false, last()) } }
            "clip" => if OpenClipboard(null_mut()) != 0 { out(true, "clipboard opened") } else { out(false, last()) },
            "msg" => { let h = FindWindowW(w(arg(1)).as_ptr(), null()); if h.is_null() { out(false, "no such window visible") } if PostMessageW(h, 0, 0, 0) != 0 { out(true, "message posted") } else { out(false, last()) } }
            other => panic!("unknown probe {other}"),
        }
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let hex = |s: &str| u32::from_str_radix(s, 16).unwrap();
    match a[0].as_str() {
        "run" => std::process::exit(run(&a[1], a[2] == "job", &a[3], &a[4..]) as i32),
        "ac" => println!("{}", sid_text(container(&a[1]))),
        "capsid" => println!("{}", sid_text(capability(&a[1]))),
        "delac" => println!("delete 0x{:08x}", unsafe { DeleteAppContainerProfile(w(&a[1]).as_ptr()) }),
        "acl" => acl(&a[1], &a[2], hex(&a[3]), hex(&a[4]), a.len() > 5),
        "sddl" => unsafe { let (mut d, mut sd) = (null_mut(), null_mut()); assert_eq!(GetNamedSecurityInfoW(w(&a[1]).as_ptr(), 1, 4, null_mut(), null_mut(), &mut d, null_mut(), &mut sd), 0); println!("{}", show(sd)); },
        "nullsddl" => null_device(None),
        "nullgrant" => null_device(Some(&a[1])),
        "pipeproxy" => pipeproxy(&a[1], &a[2], &a[3]),
        "p" => probe(&a[1..]),
        other => panic!("unknown command {other}"),
    }
}
