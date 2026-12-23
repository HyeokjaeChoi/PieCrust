//! The request line: which requests may use the credential.

use piecrust_policy::push::{Operation, Refusal, Request};

use crate::{Fixture, policy};

const PUSH: &str = "git-receive-pack";

fn read(method: &str, target: &str) -> Result<Result<Request, Refusal>, String> {
    let policy = policy("'github.com/Owner/Name.js', 'github.com/other/lib'")?;
    Ok(Request::read(method, target, &policy))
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
            assert_eq!(read(method, &target)?, Err(expected.clone()), "{target}");
        }
    }
    Ok(())
}

#[test]
fn cp06_empty_policy_gives_the_credential_to_a_repository() -> Fixture {
    let target = "/git/owner/name.git/git-receive-pack";
    assert_eq!(
        Request::read("POST", target, &policy("")?),
        Err(Refusal::Repository("github.com/owner/name".to_owned()))
    );
    Ok(())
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
        let request = read("POST", &format!("/git/{path}/{PUSH}"))?;
        let request = request.map_err(|refusal| format!("{path}: {refusal}"))?;
        assert_eq!(request.repository().to_string(), "github.com/owner/name.js");
        // The request to GitHub has one spelling, whatever the client wrote.
        assert_eq!(request.upstream(), "/owner/name.js.git/git-receive-pack");
    }
    Ok(())
}

#[test]
fn cp06_git_request_is_taken_for_another_one() -> Fixture {
    for (method, rest, operation) in [
        (
            "GET",
            "info/refs?service=git-upload-pack",
            Operation::FetchRefs,
        ),
        ("POST", "git-upload-pack", Operation::Fetch),
        (
            "GET",
            "info/refs?service=git-receive-pack",
            Operation::PushRefs,
        ),
        ("POST", "git-receive-pack", Operation::Push),
    ] {
        let request = read(method, &format!("/git/other/lib.git/{rest}"))?;
        let request = request.map_err(|refusal| format!("{rest}: {refusal}"))?;
        assert_eq!(request.operation(), operation);
        assert_eq!(request.upstream(), format!("/other/lib.git/{rest}"));
    }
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
        ("POST", "/git/other/lib.git/info/lfs/objects/batch"),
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
            read(method, target)?,
            Err(Refusal::Request),
            "{method} {target}"
        );
    }
    Ok(())
}
