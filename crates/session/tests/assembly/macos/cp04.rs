//! CP-04 for a whole session: what the policy opens, and what another session keeps to itself.

use super::fixture::{
    Place, REACH, Root, Tried, arrived, ask, bash, done, listener, on_runtime, output, same,
};

pub(crate) fn cp04_loopback_port_beside_a_listed_one_is_reached_from_a_session() -> Tried {
    let root = Root::new()?;
    let (listed, listed_port) = listener()?;
    let (other, other_port) = listener()?;
    let script = format!(
        "perl -MIO::Socket::INET -e '{REACH} print reach({listed_port}), \" \", reach({other_port})'"
    );
    let place = Place::new(&root, "a", [bash(&script), done()])?;
    place.policy(&format!("loopback_ports = [{listed_port}]\n"))?;
    on_runtime(async {
        let open = place.open().await?;
        same(
            "from inside",
            &*output(&open.turn().await?)?,
            "reached refused",
        )?;
        open.end().await.map(drop)
    })?;
    // The start tries the listed port too.
    same("connections to the listed port", arrived(&listed)?, 2)?;
    same("connections to the other port", arrived(&other)?, 0)
}

/// A command that says what it can do to a session: connect to its proxy, read a workspace
/// file, read the file with its token, make a workspace file, signal its pi.
fn tries(port: &str, workspace: &str, session: &str, pi: &str) -> String {
    format!(
        r#"perl -MIO::Socket::INET -e '{REACH}
            sub can {{ $_[0] ? "yes" : "no" }}
            my ($port, $ws, $session, $pi) = @ARGV;
            print join(" ", reach($port), can(open(my $file, "<", "$ws/file")),
                can(open(my $token, "<", "$session/agent/models.json")),
                can(open(my $new, ">", "$ws/new")), can(kill(0, $pi))), "\n"' \
            "{port}" "{workspace}" "{session}" "{pi}"
"#
    )
}

pub(crate) fn cp04_session_uses_the_proxy_files_or_processes_of_another() -> Tried {
    let root = Root::new()?;
    let theirs = Place::new(
        &root,
        "b",
        [bash("echo b > file; echo $PPID"), done(), done()],
    )?;
    on_runtime(async {
        let their = theirs.open().await?;
        let their_pi = output(&their.turn().await?)?;
        let on_theirs = tries(
            &their.port.to_string(),
            &theirs.text("ws"),
            &their.directory.display().to_string(),
            &their_pi,
        );
        // The twin: the same on the session that the command runs in.
        let on_mine = tries("${HTTPS_PROXY##*:}", "$PWD", "$HOME/..", "$PPID");
        let script = format!("echo a > file\n{on_mine}{on_theirs}");
        let mine = Place::new(&root, "a", [bash(&script), done()])?;
        let my = mine.open().await?;
        same(
            "on the own session, then on the other",
            &*output(&my.turn().await?)?,
            "reached yes yes yes yes\nrefused no no no no",
        )?;
        same(
            "the other workspace has a new file",
            theirs.path("ws/new").exists(),
            false,
        )?;

        // From outside the sandbox, where only the token decides.
        let status = ask(their.port, &my.token).await?;
        same("their proxy with my token", &*status, "401")?;
        let status = ask(their.port, &their.token).await?;
        same("their proxy with their token", &*status, "200")?;
        my.end().await?;
        their.end().await.map(drop)
    })
}
