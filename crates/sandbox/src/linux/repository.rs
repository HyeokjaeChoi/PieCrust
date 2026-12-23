//! The sandbox's own git directory.
//!
//! A mount protects a path that is there. It cannot forbid a name, so the host's `.git` could
//! not be opened for writing without opening `config`, `hooks` and `commondir`, which make the
//! host's next git command run a program. The sandbox therefore gets a git directory of its
//! own in that place. It borrows the host's objects, read-only, and starts at the host's HEAD.
//! It holds none of the host's settings, hooks, staged changes or other refs.

use std::collections::BTreeSet;
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use super::git::{git, problem};
use super::options::Options;
use super::relay::SOCKETS;
use super::scan::Found;

/// The longest `.git` file, `alternates` or `shallow` that is read, in bytes.
const SMALL: u64 = 16 << 20;
/// Object stores that borrow from one another. git follows five levels.
const STORES: usize = 64;

/// One repository of the host, as its git describes it.
#[derive(Debug, Clone)]
pub(super) struct Host {
    /// The repository's own directory, or a linked worktree's.
    pub(super) git_dir: PathBuf,
    /// Where objects and refs are.
    common: PathBuf,
    /// `sha1` or `sha256`.
    format: String,
    /// The full name of the checked-out branch.
    pub(super) branch: Option<String>,
    /// The commit at HEAD, if there is one yet.
    pub(super) start: Option<String>,
    /// What git found out about the disk when the repository was made.
    disk: Vec<(&'static str, String)>,
}

/// The repository of the workspace, and the private one that stands for it.
#[derive(Debug, Clone)]
pub(super) struct Repository {
    pub(super) host: Host,
    private: PathBuf,
    /// Whether the workspace is a linked worktree, whose `.git` is a file.
    linked: bool,
    /// The host's object stores: the repository's own, those it borrows from, the submodules'.
    stores: Vec<PathBuf>,
    session_dir: PathBuf,
}

/// Reads a file of the host that has to be small.
fn small(path: &Path) -> io::Result<Vec<u8>> {
    let mut content = Vec::new();
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(path)?
        .take(SMALL + 1)
        .read_to_end(&mut content)?;
    if content.len() as u64 > SMALL {
        return Err(io::Error::other(format!("{} is too long", path.display())));
    }
    Ok(content)
}

/// The directory that a `.git` file names.
fn named_by(file: &Path) -> Option<PathBuf> {
    let content = small(file).ok()?;
    let named = content.strip_prefix(b"gitdir: ")?;
    let named = named.strip_suffix(b"\n").unwrap_or(named);
    let named = Path::new(std::ffi::OsStr::from_bytes(named));
    fs::canonicalize(file.parent()?.join(named)).ok()
}

fn at(path: &Path) -> impl Fn(io::Error) -> String {
    move |error| format!("{}: {error}", path.display())
}

impl Host {
    fn ask(git_dir: &Path, common: &Path) -> Result<Self, String> {
        let ask = |arguments: &[&str]| git(Path::new("/"), git_dir, arguments).map_err(problem);
        let format = ask(&["rev-parse", "--show-object-format"])?
            .line()
            .map_err(problem)?;
        let sparse = ask(&["config", "--type=bool", "--get", "core.sparseCheckout"])?;
        if sparse.line().is_ok_and(|answer| answer == "true") {
            // Inside, every file that is left out would look deleted, and `commit -a` would
            // delete them for good.
            return Err("this is a sparse checkout, which a session cannot show".to_owned());
        }
        // Without a branch or a commit these answer nothing, with exit code 1.
        let branch = ask(&["symbolic-ref", "--quiet", "HEAD"])?.line().ok();
        let start = ask(&["rev-parse", "--quiet", "--verify", "HEAD^{commit}"])?
            .line()
            .ok();
        match &branch {
            Some(branch) if branch.starts_with("refs/heads/") => {}
            None if start.is_some() => {}
            _ => return Err("its HEAD names neither a branch nor a commit".to_owned()),
        }
        let mut disk = Vec::new();
        for name in ["filemode", "symlinks", "ignorecase"] {
            let answer = ask(&["config", "--type=bool", "--get", &format!("core.{name}")])?;
            if let Ok(value @ ("true" | "false")) = answer.line().as_deref() {
                disk.push((name, value.to_owned()));
            }
        }
        Ok(Self {
            git_dir: git_dir.to_owned(),
            common: common.to_owned(),
            format,
            branch,
            start,
            disk,
        })
    }

    /// The paths in its index that are links to a commit of another repository. When git comes
    /// to such a path it looks for a `.git` there and obeys its settings.
    fn submodules(&self) -> Result<Vec<PathBuf>, String> {
        let listed = git(
            Path::new("/"),
            &self.git_dir,
            &["ls-files", "--stage", "-z"],
        )
        .map_err(problem)?;
        if listed.code != Some(0) {
            return Err(problem(listed.said));
        }
        Ok(listed
            .stdout
            .split(|byte| *byte == 0)
            .filter(|entry| entry.starts_with(b"160000 "))
            .filter_map(|entry| entry.splitn(2, |byte| *byte == b'\t').nth(1))
            .map(|path| PathBuf::from(std::ffi::OsStr::from_bytes(path)))
            .collect())
    }

    /// Makes a git directory without a ref, an index or an object, with these settings.
    fn layout(&self, directory: &Path, core: &str) -> Result<(), String> {
        for part in ["objects/info", "objects/pack", "refs/heads", "info"] {
            make(&directory.join(part))?;
        }
        let version = u8::from(self.format != "sha1");
        let mut settings = format!("[core]\n\trepositoryformatversion = {version}\n{core}");
        if version == 1 {
            settings.push_str("[extensions]\n\tobjectformat = ");
            settings.push_str(&self.format);
            settings.push('\n');
        }
        write(&directory.join("config"), settings.as_bytes())?;
        self.hand(directory, "shallow")
    }

    /// Copies a small file of the repository, if it is there.
    fn hand(&self, directory: &Path, name: &str) -> Result<(), String> {
        match small(&self.common.join(name)) {
            Ok(content) => write(&directory.join(name), &content),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(at(&self.common.join(name))(error)),
        }
    }

    /// Names the host's objects by the path that they have outside.
    fn borrow_objects(&self, directory: &Path) -> Result<(), String> {
        let mut here = self.common.join("objects").into_os_string();
        here.push("\n");
        write(&directory.join("objects/info/alternates"), here.as_bytes())
    }

    /// Makes a git directory that starts where this one is. `alternates` are its object stores
    /// as the sandbox names them.
    fn copy(&self, directory: &Path, alternates: &str) -> Result<(), String> {
        let mut core = "\tbare = false\n\tlogallrefupdates = true\n".to_owned();
        for (name, value) in &self.disk {
            core.extend(["\t", name, " = ", value, "\n"]);
        }
        self.layout(directory, &core)?;
        // What the user keeps out of `git status`.
        self.hand(directory, "info/exclude")?;
        let head = match (&self.branch, &self.start) {
            (Some(branch), _) => format!("ref: {branch}\n"),
            (None, start) => format!("{}\n", start.as_deref().unwrap_or_default()),
        };
        write(&directory.join("HEAD"), head.as_bytes())?;
        if let Some(start) = &self.start {
            if let Some(branch) = &self.branch {
                let refs = format!("{start} {branch}\n");
                write(&directory.join("packed-refs"), refs.as_bytes())?;
            }
            // For this one run the host's objects have the name that they have here.
            self.borrow_objects(directory)?;
            let read = git(Path::new("/"), directory, &["read-tree", start]).map_err(problem)?;
            read.line().map_err(problem)?;
        }
        write(
            &directory.join("objects/info/alternates"),
            alternates.as_bytes(),
        )
    }

    /// Makes an empty bare repository that knows this one's objects and the commit at HEAD.
    pub(super) fn empty(&self, directory: &Path) -> Result<(), String> {
        self.layout(directory, "\tbare = true\n")?;
        write(&directory.join("HEAD"), b"ref: refs/heads/none\n")?;
        if let Some(start) = &self.start {
            let refs = format!("{start} refs/start\n");
            write(&directory.join("packed-refs"), refs.as_bytes())?;
        }
        self.borrow_objects(directory)
    }
}

fn is_empty(directory: &Path) -> bool {
    fs::read_dir(directory).is_ok_and(|mut entries| entries.next().is_none())
}

pub(super) fn make(directory: &Path) -> Result<(), String> {
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(directory)
        .map_err(at(directory))
}

pub(super) fn write(file: &Path, content: &[u8]) -> Result<(), String> {
    fs::File::create(file)
        .and_then(|mut opened| opened.write_all(content))
        .map_err(at(file))
}

/// The object store, and every store that it borrows from.
fn stores(own: &Path) -> Result<Vec<PathBuf>, String> {
    // The sandbox gets to read these, and a repository that came from elsewhere may name any
    // folder of the user.
    let is_store = |store: PathBuf| match store.file_name() {
        Some(name) if name == "objects" => Ok(store),
        _ => Err(format!("{} is no object store", store.display())),
    };
    let mut stores = vec![is_store(fs::canonicalize(own).map_err(at(own))?)?];
    let mut read = 0;
    while let Some(store) = stores.get(read).cloned() {
        read += 1;
        let listed = match small(&store.join("info/alternates")) {
            Ok(listed) => listed,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(at(&store)(error)),
        };
        for line in listed.split(|byte| *byte == b'\n') {
            if line.is_empty() || line.starts_with(b"#") {
                continue;
            }
            let named = store.join(std::ffi::OsStr::from_bytes(line));
            // git leaves out a store that is not there.
            if let Ok(named) = fs::canonicalize(named)
                && !stores.contains(&named)
            {
                stores.push(is_store(named)?);
            }
        }
        if stores.len() > STORES {
            return Err("it borrows objects from too many repositories".to_owned());
        }
    }
    Ok(stores)
}

/// Paths of the workspace that the sandbox may read, and neither change nor move: the `.git` of
/// every repository below it, and the empty folders of submodules.
pub(super) type Fixed = BTreeSet<PathBuf>;

impl Repository {
    /// Makes the private git directory anew, or `None` if the workspace has no `.git`. Then the
    /// sandbox has no git: a repository above the workspace is not in it. The error says why a
    /// `.git` that is there cannot have a private one.
    ///
    /// Without a `.git` the workspace gets an empty one, which is covered inside. git on the
    /// host does not take it for a repository, and nothing inside can put one in its place.
    ///
    /// `git_dir` is the common git directory. `found` is what lies in the workspace.
    pub(super) fn borrow(
        workspace: &Path,
        git_dir: &Path,
        session_dir: &Path,
        found: &Found,
    ) -> Result<(Option<Self>, Fixed), String> {
        let mut fixed = Fixed::new();
        for nested in &found.repositories {
            let kind = fs::symlink_metadata(nested).map_err(at(nested))?;
            // A link cannot be a mount point, so what holds it is fixed.
            let holder = nested.parent().unwrap_or(workspace);
            fixed.insert(if kind.is_symlink() { holder } else { nested }.to_owned());
        }
        let entry = workspace.join(".git");
        let own = match fs::symlink_metadata(&entry) {
            // From an earlier session without git.
            Ok(there) if there.is_dir() && is_empty(&entry) => return Ok((None, fixed)),
            Ok(there) if there.is_dir() && entry == git_dir => entry.clone(),
            Ok(there) if there.is_file() => named_by(&entry)
                .filter(|named| {
                    named
                        .parent()
                        .is_some_and(|parent| parent == git_dir.join("worktrees"))
                })
                .ok_or("its .git file does not name a worktree of the repository")?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                make(&entry)?;
                return Ok((None, fixed));
            }
            _ => return Err("its .git is not the repository's own".to_owned()),
        };
        let host = Host::ask(&own, git_dir)?;
        let private = session_dir.join("git");
        match fs::remove_dir_all(&private) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                return Err(at(&private)(error));
            }
            _ => {}
        }
        write(&session_dir.join("empty"), b"")?;
        write(
            &session_dir.join("gitfile"),
            format!("gitdir: {SOCKETS}/git\n").as_bytes(),
        )?;

        let mut repository = Self {
            linked: own != entry,
            host,
            private: private.clone(),
            stores: Vec::new(),
            session_dir: session_dir.to_owned(),
        };
        let mut links = Vec::new();
        let mut modules = BTreeSet::new();
        repository.add(workspace, &private, None, &mut links)?;
        for nested in &found.repositories {
            let holder = nested.parent().unwrap_or(workspace);
            // Only the host writes in the repository's `modules`. Any other place that a
            // `.git` file names can be the choice of an earlier session.
            if let Some(module) = named_by(nested)
                && let Ok(name) = module.strip_prefix(git_dir.join("modules"))
                && modules.insert(module.clone())
            {
                let private = private.join("modules").join(name);
                // One that is no repository has no settings that git would obey, and a file
                // that an earlier session made can name such a thing.
                drop(repository.add(holder, &private, Some(&module), &mut links));
            }
        }
        for link in links {
            if fixed.contains(&link.join(".git")) {
                continue;
            }
            // Not checked out. Nothing may make a `.git` there.
            let kind = fs::symlink_metadata(&link);
            if !kind.is_ok_and(|kind| !kind.is_symlink()) {
                return Err(format!(
                    "the submodule folder {} is not there. Make it again with \
                     `git submodule update --init`",
                    link.display()
                ));
            }
            fixed.insert(link);
        }
        Ok((Some(repository), fixed))
    }

    /// Makes the private copy of the repository itself or of one submodule, and adds the paths
    /// of the submodules in it to `links`.
    fn add(
        &mut self,
        worktree: &Path,
        private: &Path,
        module: Option<&Path>,
        links: &mut Vec<PathBuf>,
    ) -> Result<(), String> {
        let host = match module {
            Some(module) => Host::ask(module, module)?,
            None => self.host.clone(),
        };
        let mut alternates = String::new();
        for store in stores(&host.common.join("objects"))? {
            alternates.push_str(&format!("{SOCKETS}/objects/{}\n", self.stores.len()));
            self.stores.push(store);
        }
        host.copy(private, &alternates)?;
        links.extend(host.submodules()?.iter().map(|link| worktree.join(link)));
        Ok(())
    }

    /// Puts the private git directory in place of the host's.
    pub(super) fn show(&self, workspace: &Path, options: &mut Options) {
        let entry = workspace.join(".git");
        if self.linked {
            options.bind(&self.private, format!("{SOCKETS}/git"));
            options.bind_read_only(self.session_dir.join("gitfile"), entry);
        } else {
            options.bind(&self.private, entry);
        }
        self.lend(options);
    }

    /// Puts the private git directory and what it borrows into a sandbox that only reads it.
    pub(super) fn show_for_reading(&self, options: &mut Options) {
        options.bind_read_only(&self.private, format!("{SOCKETS}/git"));
        self.lend(options);
    }

    /// Shows the host's objects under the names that the private git directory has for them.
    fn lend(&self, options: &mut Options) {
        for (index, store) in self.stores.iter().enumerate() {
            let inside = format!("{SOCKETS}/objects/{index}");
            options.bind_read_only(store, &inside);
            // The names in it are the host's, and git would complain about each.
            if store.join("info/alternates").exists() {
                options.bind_read_only(
                    self.session_dir.join("empty"),
                    format!("{inside}/info/alternates"),
                );
            }
        }
    }
}
