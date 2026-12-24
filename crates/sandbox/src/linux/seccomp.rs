//! The system call filter: everything passes except what reaches past namespaces and mounts.
//!
//! By hand rather than with `seccompiler`: that crate gives one errno to a whole filter and
//! does not know the x32 numbers, which a list of refusals has to close as well.

/// One instruction of classic BPF: code, jump if true, jump if false, operand.
type Instruction = (u16, u8, u8, u32);

const LOAD: u16 = 0x20;
const EQUAL: u16 = 0x15;
#[cfg(target_arch = "x86_64")]
const AT_LEAST: u16 = 0x35;
const ANY_BIT: u16 = 0x45;
const RETURN: u16 = 0x06;

/// Where `struct seccomp_data` keeps things.
const NUMBER: u32 = 0;
const ARCHITECTURE: u32 = 4;
/// The lower half of an argument. The kernel reads no more of the ones judged here.
const fn argument(index: u32) -> u32 {
    16 + 8 * index
}

#[cfg(target_arch = "x86_64")]
const OWN_ARCHITECTURE: u32 = 0xC000_003E;
#[cfg(target_arch = "aarch64")]
const OWN_ARCHITECTURE: u32 = 0xC000_00B7;
/// The bit that marks an x32 call, which has the architecture of an ordinary one.
#[cfg(target_arch = "x86_64")]
const X32: u32 = 0x4000_0000;

const ALLOW: Instruction = (RETURN, 0, 0, libc::SECCOMP_RET_ALLOW);
const KILL: Instruction = (RETURN, 0, 0, libc::SECCOMP_RET_KILL_PROCESS);

const fn refuse(errno: i32) -> Instruction {
    (
        RETURN,
        0,
        0,
        libc::SECCOMP_RET_ERRNO | errno.cast_unsigned(),
    )
}

/// Not in libc for every architecture; the number is the same on all.
const FCHMODAT2: i64 = 452;

/// Calls that are refused whatever they ask.
const REFUSED: [(i64, i32); 11] = [
    // The session keyring is inherited, and no namespace hides it.
    (libc::SYS_add_key, libc::EPERM),
    (libc::SYS_request_key, libc::EPERM),
    (libc::SYS_keyctl, libc::EPERM),
    // The kernel's messages are about the whole machine.
    (libc::SYS_syslog, libc::EPERM),
    // Wide kernel interfaces that no tool of a coding session needs.
    (libc::SYS_bpf, libc::EPERM),
    (libc::SYS_perf_event_open, libc::EPERM),
    (libc::SYS_userfaultfd, libc::EPERM),
    // A ring does its work without system calls, so past this filter. Programs that find
    // "no such call" use ordinary ones.
    (libc::SYS_io_uring_setup, libc::ENOSYS),
    (libc::SYS_io_uring_enter, libc::ENOSYS),
    (libc::SYS_io_uring_register, libc::ENOSYS),
    // Its mode lies in memory, where a filter cannot look for the set-user-ID bit.
    (libc::SYS_openat2, libc::ENOSYS),
];

/// Calls that set a file's mode, and the argument that holds it.
#[cfg(target_arch = "x86_64")]
const MODES: [(i64, u32); 7] = [
    (libc::SYS_chmod, 1),
    (libc::SYS_fchmod, 1),
    (libc::SYS_fchmodat, 2),
    (FCHMODAT2, 2),
    (libc::SYS_creat, 1),
    (libc::SYS_mknod, 1),
    (libc::SYS_mknodat, 2),
];
#[cfg(target_arch = "aarch64")]
const MODES: [(i64, u32); 4] = [
    (libc::SYS_fchmod, 1),
    (libc::SYS_fchmodat, 2),
    (FCHMODAT2, 2),
    (libc::SYS_mknodat, 2),
];
/// Calls that open a file, and the arguments that hold the flags and the mode.
#[cfg(target_arch = "x86_64")]
const OPENS: [(i64, u32, u32); 2] = [(libc::SYS_open, 1, 2), (libc::SYS_openat, 2, 3)];
#[cfg(target_arch = "aarch64")]
const OPENS: [(i64, u32, u32); 1] = [(libc::SYS_openat, 2, 3)];
/// With one of these, and only then, an open reads its mode.
const MAKES_A_FILE: u32 = (libc::O_CREAT | (libc::O_TMPFILE & !libc::O_DIRECTORY)).cast_unsigned();
/// Set-user-ID and set-group-ID: another user who runs such a file becomes this one.
const SET_ID: u32 = 0o6000;

/// Unix, IPv4, IPv6 and netlink. All four end at the namespaces; vsock does not.
const FAMILIES: [i32; 4] = [
    libc::AF_UNIX,
    libc::AF_INET,
    libc::AF_INET6,
    libc::AF_NETLINK,
];
/// Two put characters into the terminal, as if the user had typed them. Two make a snapshot of
/// a btrfs subvolume, in which nothing is covered: `BTRFS_IOC_SNAP_CREATE` and its second version.
const CONTROLS: [u32; 4] = [
    libc::TIOCSTI as u32,
    libc::TIOCLINUX as u32,
    0x5000_9401,
    0x5000_9417,
];

/// The filter as `bwrap --seccomp` reads it.
pub(crate) fn filter() -> Vec<u8> {
    let mut program = vec![
        (LOAD, 0, 0, ARCHITECTURE),
        (EQUAL, 1, 0, OWN_ARCHITECTURE),
        KILL,
        (LOAD, 0, 0, NUMBER),
    ];
    #[cfg(target_arch = "x86_64")]
    program.extend([(AT_LEAST, 0, 1, X32), refuse(libc::ENOSYS)]);

    // Every body returns, so the number is still loaded for the next comparison.
    let mut on = |number: i64, body: &[Instruction]| {
        program.push((EQUAL, 0, body.len() as u8, number as u32));
        program.extend(body);
    };
    for (number, errno) in REFUSED {
        on(number, &[refuse(errno)]);
    }
    for number in [libc::SYS_socket, libc::SYS_socketpair] {
        let mut body = vec![(LOAD, 0, 0, argument(0))];
        body.extend(FAMILIES.iter().enumerate().map(|(index, family)| {
            let to_allow = FAMILIES.len() - index;
            (EQUAL, to_allow as u8, 0, family.cast_unsigned())
        }));
        body.extend([refuse(libc::EAFNOSUPPORT), ALLOW]);
        on(number, &body);
    }
    let mut body = vec![(LOAD, 0, 0, argument(1))];
    body.extend(CONTROLS.iter().enumerate().map(|(index, control)| {
        let to_refuse = CONTROLS.len() - index;
        (EQUAL, to_refuse as u8, 0, *control)
    }));
    body.extend([ALLOW, refuse(libc::EPERM)]);
    on(libc::SYS_ioctl, &body);
    for (number, mode) in MODES {
        on(
            number,
            &[
                (LOAD, 0, 0, argument(mode)),
                (ANY_BIT, 0, 1, SET_ID),
                refuse(libc::EPERM),
                ALLOW,
            ],
        );
    }
    for (number, flags, mode) in OPENS {
        on(
            number,
            &[
                (LOAD, 0, 0, argument(flags)),
                (ANY_BIT, 0, 3, MAKES_A_FILE),
                (LOAD, 0, 0, argument(mode)),
                (ANY_BIT, 0, 1, SET_ID),
                refuse(libc::EPERM),
                ALLOW,
            ],
        );
    }
    program.push(ALLOW);

    let mut bytes = Vec::with_capacity(program.len() * 8);
    for (code, when_true, when_false, operand) in program {
        bytes.extend(code.to_ne_bytes());
        bytes.extend([when_true, when_false]);
        bytes.extend(operand.to_ne_bytes());
    }
    bytes
}
