//! The request line: which requests may use the credential.

use piecrust_policy::git::{Advertised, Forward, Refusal, Request};

use crate::{EMPTY_PACK, Fixture, NEW, OLD, packet, policy};

const PUSH: &str = "git-receive-pack";

fn read(method: &str, target: &str) -> Result<Result<Request, Refusal>, String> {
    let policy = policy("'github.com/Owner/Name.js', 'github.com/other/lib'")?;
    Ok(Request::read(method, target, None, &policy))
}

fn refusal(method: &str, target: &str) -> Result<Option<Refusal>, String> {
    Ok(read(method, target)?.err())
}

#[test]
fn cp06_unlisted_repository_gets_the_credential() -> Fixture {
    for (path, name) in [
        ("owner/secret.git", "owner/secret"),
        ("owner/name", "owner/name"),
        ("owner/lib", "owner/lib"),
        ("other/name.js", "other/name.js"),
        ("owner/name.js2", "owner/name.js2"),
        ("owner2/name.js", "owner2/name.js"),
        ("OWNER/SECRET", "owner/secret"),
    ] {
        let expected = Refusal::Repository(format!("github.com/{name}"));
        for (method, rest) in [
            ("GET", "info/refs?service=git-upload-pack"),
            ("POST", "git-upload-pack"),
            ("GET", "info/refs?service=git-receive-pack"),
            ("POST", PUSH),
        ] {
            let target = format!("/git/{path}/{rest}");
            assert_eq!(
                refusal(method, &target)?,
                Some(expected.clone()),
                "{target}"
            );
        }
    }
    Ok(())
}

#[test]
fn cp06_empty_policy_gives_the_credential_to_a_repository() -> Fixture {
    let target = "/git/owner/name.git/git-receive-pack";
    let refusal = Request::read("POST", target, None, &policy("")?).err();
    let expected = Refusal::Repository("github.com/owner/name".to_owned());
    assert_eq!(refusal, Some(expected));
    Ok(())
}

/// Everything that is sent to GitHub without a question.
fn forwarded(request: Request) -> Result<Forward, String> {
    match request {
        Request::Refs(refs) => Ok(refs),
        Request::Fetch(fetch) => {
            let end = b"00000009done\n".to_vec();
            let fetch = fetch.check(end, &Advertised::default());
            fetch.map_err(|refusal| refusal.to_string())
        }
        Request::Push(_) => Err("a push".to_owned()),
    }
}

/// GitHub answered each of these spellings of `git/git` with that repository.
#[test]
fn cp06_other_spelling_of_a_listed_repository_is_another_one() -> Fixture {
    for path in [
        "owner/name.js",
        "owner/name.js.git",
        "Owner/Name.js.git",
        "OWNER/NAME.JS",
    ] {
        let request = read("POST", &format!("/git/{path}/git-upload-pack"))?;
        let request = request.map_err(|refusal| format!("{path}: {refusal}"))?;
        // The request to GitHub has one spelling, whatever the client wrote.
        assert_eq!(
            forwarded(request)?.path,
            "/owner/name.js.git/git-upload-pack"
        );
    }
    Ok(())
}

#[test]
fn cp06_git_request_is_taken_for_another_one() -> Fixture {
    for (method, rest) in [
        ("GET", "info/refs?service=git-upload-pack"),
        ("POST", "git-upload-pack"),
        ("GET", "info/refs?service=git-receive-pack"),
    ] {
        let request = read(method, &format!("/git/other/lib.git/{rest}"))?;
        let request = request.map_err(|refusal| format!("{rest}: {refusal}"))?;
        let forward = forwarded(request)?;
        assert_eq!(forward.method, method);
        assert_eq!(forward.path, format!("/other/lib.git/{rest}"));
        assert_eq!(forward.body.is_empty(), method == "GET");
    }
    Ok(())
}

/// The path that is sent to is the one that was asked about, with two repositories listed.
#[test]
fn cp01_push_is_sent_to_another_repository_than_shown() -> Fixture {
    for (path, shown, sent) in [
        (
            "OTHER/Lib",
            "github.com/other/lib",
            "/other/lib.git/git-receive-pack",
        ),
        (
            "owner/name.js.git",
            "github.com/owner/name.js",
            "/owner/name.js.git/git-receive-pack",
        ),
    ] {
        let request = read("POST", &format!("/git/{path}/{PUSH}"))?;
        let Ok(Request::Push(reader)) = request else {
            return Err(format!("{path}: {request:?}"));
        };
        let line = format!("{OLD} {NEW} refs/heads/main\0report-status");
        let body = [packet(line.as_bytes()), b"0000".to_vec()].concat();
        let commands = match reader.read(&body) {
            Ok(piecrust_policy::git::Progress::Done(Some(commands), _)) => commands,
            other => return Err(format!("{path}: {other:?}")),
        };
        let upload = commands.decide().map(crate::complete);
        let upload = upload.map_err(|refusal| refusal.to_string())?;
        assert_eq!(upload.push().repository().to_string(), shown);
        let sending = crate::approved::send(upload)?;
        assert_eq!(sending.path, sent);
        assert_eq!(
            sending.content_length,
            (sending.section.len() + EMPTY_PACK.len()) as u64
        );
    }
    Ok(())
}

/// Protocol 1 and whatever else a client writes there become protocol 0. A push has no
/// version, and a header with one would change what its offer looks like.
#[test]
fn cp06_protocol_header_of_the_client_reaches_github() -> Fixture {
    let policy = policy("'github.com/other/lib'")?;
    for (header, expected) in [
        (None, None),
        (Some("version=2"), Some("version=2")),
        (Some("version=1"), None),
        (Some("version=0"), None),
        (Some("version=2:x"), None),
        (Some("Version=2"), None),
        (Some(""), None),
    ] {
        for (method, rest) in [
            ("GET", "info/refs?service=git-upload-pack"),
            ("GET", "info/refs?service=git-receive-pack"),
        ] {
            let target = format!("/git/other/lib/{rest}");
            let request = Request::read(method, &target, header, &policy);
            let request = request.map_err(|refusal| refusal.to_string())?;
            let expected = expected.filter(|_| rest.contains("upload"));
            assert_eq!(
                forwarded(request)?.git_protocol,
                expected,
                "{header:?} {rest}"
            );
        }
    }
    Ok(())
}

/// It never gets the credential, and its user hears why.
#[test]
fn cp06_large_files_are_forwarded_or_refused_without_a_reason() -> Fixture {
    for (method, target) in [
        ("POST", "/git/other/lib.git/info/lfs/objects/batch"),
        ("POST", "/git/other/lib.git/info/lfs/locks/verify"),
        ("GET", "/git/other/lib/info/lfs/locks?limit=1"),
    ] {
        let refused = refusal(method, target)?;
        assert_eq!(refused, Some(Refusal::LargeFiles), "{method} {target}");
    }
    let reason = Refusal::LargeFiles.to_string();
    assert!(reason.starts_with("git LFS is not forwarded"), "{reason}");
    Ok(())
}

#[test]
fn cp06_request_that_git_never_sends_gets_the_credential() -> Fixture {
    for (method, target) in [
        // Another method than git uses.
        ("GET", "/git/other/lib.git/git-receive-pack"),
        ("GET", "/git/other/lib.git/git-upload-pack"),
        (
            "POST",
            "/git/other/lib.git/info/refs?service=git-receive-pack",
        ),
        ("PUT", "/git/other/lib.git/git-receive-pack"),
        ("post", "/git/other/lib.git/git-receive-pack"),
        // Another service, or more than one.
        ("GET", "/git/other/lib.git/info/refs"),
        (
            "GET",
            "/git/other/lib.git/info/refs?service=git-upload-archive",
        ),
        (
            "GET",
            "/git/other/lib.git/info/refs?service=git-receive-pack&x=1",
        ),
        (
            "GET",
            "/git/other/lib.git/info/refs?x=1&service=git-receive-pack",
        ),
        (
            "GET",
            "/git/other/lib.git/info/refs?service=git-receive-pack&service=git-upload-pack",
        ),
        (
            "GET",
            "/git/other/lib.git/info/refs?service=git%2Dreceive%2Dpack",
        ),
        (
            "GET",
            "/git/other/lib.git/info/refs?service=GIT-RECEIVE-PACK",
        ),
        (
            "POST",
            "/git/other/lib.git/git-receive-pack?service=git-receive-pack",
        ),
        ("POST", "/git/other/lib.git/git-receive-pack?"),
        ("POST", "/git/other/lib.git/git-receive-pack/"),
        ("POST", "/git/other/lib.git/git-receive-pack;x"),
        ("POST", "/git/other/lib.git/git-receive-pack#x"),
        ("POST", "/git/other/lib.git/git-receive-pack "),
        ("POST", "/git/other/lib.git/git-upload-archive"),
        ("POST", "/git/other/lib.git/info/lfs"),
        ("GET", "/git/other/lib.git/HEAD"),
        ("GET", "/git/other/lib.git/objects/info/packs"),
        ("GET", "/git/other/lib.git"),
        ("GET", "/git/other/lib.git/"),
        ("GET", "/git/other"),
        // GitHub itself reads some of these as other/lib.
        ("POST", "/git/other//lib.git/git-receive-pack"),
        ("POST", "/git//other/lib.git/git-receive-pack"),
        ("POST", "/git/other/lib.git//git-receive-pack"),
        ("POST", "/git/other/lib.GIT/git-receive-pack"),
        ("POST", "/git/other/lib.git.git/git-receive-pack"),
        ("POST", "/git/other/lib%2egit/git-receive-pack"),
        ("POST", "/git/other/%6cib.git/git-receive-pack"),
        ("POST", "/git/other%2flib.git/git-receive-pack"),
        ("POST", "/git/other/secret/../lib.git/git-receive-pack"),
        ("POST", "/git/./other/lib.git/git-receive-pack"),
        ("POST", "/git/../other/lib.git/git-receive-pack"),
        ("POST", "/git/other/../git-receive-pack"),
        ("POST", "/git/other/.git/git-receive-pack"),
        ("POST", "/git/other/lib.git\\git-receive-pack"),
        ("POST", "/git/other/l\u{131}b.git/git-receive-pack"),
        ("POST", "/git/user@other/lib.git/git-receive-pack"),
        // Outside the prefix.
        ("POST", "/other/lib.git/git-receive-pack"),
        ("POST", "/GIT/other/lib.git/git-receive-pack"),
        ("POST", "git/other/lib.git/git-receive-pack"),
        ("POST", "/git/github.com/other/lib.git/git-receive-pack"),
        ("POST", "https://github.com/other/lib.git/git-receive-pack"),
        ("POST", "/git/"),
        ("POST", ""),
    ] {
        assert_eq!(
            refusal(method, target)?,
            Some(Refusal::Request),
            "{method} {target}"
        );
    }
    Ok(())
}
