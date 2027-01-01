//! What the editor sends as a prompt, as the words and the files of one of PieCrust's own.
//!
//! A path is only named: the harness reads the file itself, inside the sandbox, if it may. Content
//! goes by the rules for attached files.

use std::path::{Path, PathBuf};

use piecrust_client::MAX_PROMPT;
use piecrust_client::attach::{Attachment, Folders, Tray, Upload, closed_of};
use piecrust_core::{FilePath, quoted};
use serde_json::{Map, Value};

use crate::shared::wire::{Fault, repeated};
use crate::shared::within::within;

/// Bytes of an address with a scheme that editors make up. A path of the system is shorter, with
/// each of its bytes as `%XX` too.
const LONGEST: usize = 16 << 10;
/// Parts of such an address, of which each may be a file.
const MOST_PARTS: usize = 64;
/// Schemes in a row that an address may have, like `jar:file:`, of which each may be the last.
const MOST_SCHEMES: usize = 4;

/// Where the session is.
pub(crate) struct Place<'a> {
    pub(crate) home: &'a Path,
    pub(crate) folders: &'a Folders,
}

#[derive(Debug)]
pub(crate) struct Prompt {
    pub(crate) text: String,
    pub(crate) files: Vec<Upload>,
}

pub(crate) fn read(blocks: Option<&Value>, place: &Place) -> Result<Prompt, Fault> {
    let blocks = blocks.and_then(Value::as_array);
    let blocks = blocks.ok_or_else(|| Fault::wrong("prompt가 배열이 아닙니다"))?;
    let mut text = String::new();
    let mut tray = Tray::default();
    // Of each attached content, what it may be from.
    let mut from = Vec::new();
    for block in blocks {
        let string = |name| block.get(name).and_then(Value::as_str);
        let needs = |name| string(name).ok_or_else(|| missing(name));
        match string("type") {
            Some("text") => text.push_str(needs("text")?),
            Some("resource_link") => text.push_str(&Source::read(needs("uri")?).named(place)),
            Some("image") => {
                let source = string("uri").map(Source::read);
                let bytes = decoded(needs("data")?)?;
                let number = tray.files().len() + 1;
                let places = source
                    .as_ref()
                    .map(|source| source.places(&place.folders.workspace));
                let places = places.transpose()?;
                let attached = attach(source, format!("image-{number}"), bytes)?;
                if !attached.is_image() {
                    let why = "그림은 PNG, JPEG, GIF, WebP만 받습니다";
                    return Err(Fault::wrong(why));
                }
                from.extend(places.map(|places| (attached.name.clone(), places)));
                tray.add(attached).map_err(Fault::wrong)?;
            }
            Some("resource") => {
                let resource = block.get("resource").and_then(Value::as_object);
                let resource = resource.ok_or_else(|| missing("resource"))?;
                let (source, bytes) = embedded(resource)?;
                let named = source.named(place);
                let places = source.places(&place.folders.workspace)?;
                let attached = attach(Some(source), "resource".to_owned(), bytes)?;
                from.push((attached.name.clone(), places));
                text.push_str(&named);
                tray.add(attached).map_err(Fault::wrong)?;
            }
            Some("audio") => return Err(Fault::wrong("소리는 받지 않습니다. 글로 보내세요")),
            Some(other) => {
                let why = format!("프롬프트에 넣을 수 없는 종류입니다: {}", repeated(other));
                return Err(Fault::wrong(why));
            }
            None => return Err(missing("type")),
        }
    }
    if text.trim().is_empty() && tray.files().is_empty() {
        return Err(Fault::wrong("프롬프트가 비어 있습니다"));
    }
    if text.len() > MAX_PROMPT {
        let most = MAX_PROMPT >> 10;
        let why = format!("글은 한 번에 {most}KiB까지입니다. 긴 것은 파일로 붙이세요");
        return Err(Fault::wrong(why));
    }
    if !from.is_empty() {
        look(from, place)?;
    }
    let files = tray.uploads();
    Ok(Prompt { text, files })
}

fn missing(name: &str) -> Fault {
    Fault::wrong(format!(
        "프롬프트의 블록에 {name}이(가) 없거나 잘못됐습니다"
    ))
}

fn decoded(data: &str) -> Result<Vec<u8>, Fault> {
    let data = data.to_owned();
    let name = String::new();
    let bytes = Upload { name, data }.bytes();
    bytes.ok_or_else(|| Fault::wrong("붙인 파일이 base64가 아닙니다"))
}

fn embedded(resource: &Map<String, Value>) -> Result<(Source, Vec<u8>), Fault> {
    let string = |name| resource.get(name).and_then(Value::as_str);
    let source = Source::read(string("uri").ok_or_else(|| missing("uri"))?);
    let bytes = match (string("text"), string("blob")) {
        (Some(text), _) => text.as_bytes().to_vec(),
        (None, Some(blob)) => decoded(blob)?,
        (None, None) => return Err(missing("text")),
    };
    Ok((source, bytes))
}

/// Refuses what the user would be asked about a second time in a screen of PieCrust: here nobody
/// can be asked.
fn attach(source: Option<Source>, unnamed: String, bytes: Vec<u8>) -> Result<Attachment, Fault> {
    let name = source.as_ref().and_then(Source::name).unwrap_or(unnamed);
    // The last word of an address in the web is no name of a file.
    let is_page = source.is_some_and(|source| source.is_page());
    let file = if is_page { "" } else { &*name };
    let attached = Attachment::new(file.to_owned(), bytes);
    if attached.secret {
        return Err(closed(&name));
    }
    Ok(Attachment { name, ..attached })
}

fn closed(name: &str) -> Fault {
    Fault::wrong(format!(
        "{}: 세션에 닫혀 있거나 비밀이 든 파일로 보여 프롬프트를 보내지 않았습니다. 빼고 다시 \
         보내세요",
        repeated(name)
    ))
}

/// Refuses all of them if one may be from a file that the sandbox may not read.
fn look(from: Vec<(String, Places)>, place: &Place) -> Result<(), Fault> {
    let (home, folders) = (place.home.to_owned(), place.folders.clone());
    let looked = within(move || {
        for (name, places) in from {
            let (files, unclear) = match places {
                Places::File(None) => return Err(closed(&name)),
                Places::File(Some(file)) => (vec![file], true),
                Places::Perhaps(files) => (files, false),
            };
            let found = closed_of(&files, &home, &folders, unclear).map_err(Fault::failed)?;
            if let Some(found) = found {
                return Err(closed(&found.to_string_lossy()));
            }
        }
        Ok(())
    });
    let late = "붙인 파일의 자리가 제때 열리지 않아 프롬프트를 보내지 않았습니다";
    looked.unwrap_or_else(|| Err(Fault::failed(late)))
}

/// Where on the disk something may be from.
#[derive(Debug, PartialEq)]
enum Places {
    /// The editor says that it is this file. `None` if nobody can tell which.
    File(Option<PathBuf>),
    /// It may be one of these. The editor could send the same words without any address, so this
    /// helps against slips and is no boundary: what nobody can tell goes.
    Perhaps(Vec<PathBuf>),
}

/// What the editor says that something is, as data.
struct Source {
    /// Without its part.
    whole: String,
    file: Option<PathBuf>,
    /// What of it, as the editor wrote it: lines or a symbol. Often empty.
    part: String,
}

impl Source {
    fn read(uri: &str) -> Self {
        let end = uri.find(['?', '#']).unwrap_or(uri.len());
        let (whole, part) = uri.split_at(end);
        let path = scheme(whole).filter(|(scheme, _)| scheme.eq_ignore_ascii_case("file"));
        let path = path.map(|(_, path)| match path.strip_prefix("//") {
            Some(path) => path.strip_prefix("localhost").unwrap_or(path),
            None => path,
        });
        // Some send the bare path.
        let path = path.map_or_else(|| Some(whole.to_owned()), decode);
        let file = path.filter(|path| path.starts_with('/'));
        Self {
            whole: whole.to_owned(),
            file: file.map(PathBuf::from),
            part: part.to_owned(),
        }
    }

    /// A page in the web, and no file.
    fn is_page(&self) -> bool {
        let scheme = scheme(&self.whole);
        scheme.is_some_and(|(scheme, _)| {
            ["http", "https"]
                .iter()
                .any(|web| scheme.eq_ignore_ascii_case(web))
        })
    }

    /// Editors have schemes of their own, with the path or in the query a file of the disk, or
    /// something else that looks like one.
    fn places(&self, workspace: &Path) -> Result<Places, Fault> {
        let scheme = scheme(&self.whole);
        if scheme.is_some_and(|(scheme, _)| scheme.eq_ignore_ascii_case("file")) {
            return Ok(Places::File(self.file.clone()));
        }
        if self.is_page() {
            return Ok(Places::Perhaps(Vec::new()));
        }
        if self.whole.len() + self.part.len() > LONGEST {
            let most = LONGEST >> 10;
            let why = format!("붙인 것의 주소는 {most}KiB까지입니다");
            return Err(Fault::wrong(why));
        }
        let parts = [&self.whole, &self.part].map(|words| words.matches([':', '&']).count());
        if parts.iter().sum::<usize>() > MOST_PARTS {
            let why = format!("붙인 것의 주소는 {MOST_PARTS}조각까지입니다");
            return Err(Fault::wrong(why));
        }
        let query = self.part.split('#').next().unwrap_or_default();
        let values = query.strip_prefix('?').unwrap_or_default().split('&');
        let values = values.map(|value| value.split_once('=').map_or(value, |(_, value)| value));
        let mut places = Vec::new();
        for words in [&*self.whole].into_iter().chain(values) {
            for path in readings(words).iter().flat_map(|words| paths(words)) {
                places.extend([Path::new("/"), workspace].map(|from| below(from, path)));
            }
        }
        Ok(Places::Perhaps(places))
    }

    /// The last name on its way.
    fn name(&self) -> Option<String> {
        let last = match &self.file {
            Some(file) => file.file_name()?.to_str()?,
            None => self.whole.rsplit('/').find(|name| !name.is_empty())?,
        };
        Some(last.to_owned())
    }

    /// The words that stand for it in the prompt. In quotes where anything in them could be taken
    /// for words of the user.
    fn named(&self, place: &Place) -> String {
        let Some(file) = &self.file else {
            return quoted(&format!("{}{}", self.whole, self.part));
        };
        let inside = file.strip_prefix(&place.folders.workspace).ok();
        let inside = inside.and_then(|path| FilePath::new(path.to_str()?));
        match inside {
            Some(path) if self.part.is_empty() => path.mention(),
            Some(path) => quoted(&format!("{}{}", path.as_str(), self.part)),
            None => quoted(&format!("{}{}", file.display(), self.part)),
        }
    }
}

/// The scheme of an address, and what follows it.
fn scheme(uri: &str) -> Option<(&str, &str)> {
    let (scheme, path) = uri.split_once(':')?;
    let named = |c: char| c.is_ascii_alphanumeric() || "+-.".contains(c);
    (scheme.starts_with(|c: char| c.is_ascii_alphabetic()) && scheme.chars().all(named))
        .then_some((scheme, path))
}

/// These words, and what they stand for once or twice encoded. A `+` is a blank for some and a `+`
/// for others.
fn readings(words: &str) -> Vec<String> {
    let mut all = vec![words.to_owned()];
    let mut from = 0;
    for _ in 0..2 {
        let last = all.len();
        for at in from..last {
            let Some(words) = all.get(at).cloned() else {
                break;
            };
            for one in [loose(&words), loose(&words.replace('+', " "))] {
                if !all.contains(&one) {
                    all.push(one);
                }
            }
        }
        from = last;
    }
    all
}

/// What in these words may be a path: all of them, and what follows a scheme and a host.
fn paths(words: &str) -> Vec<&str> {
    let mut all = vec![words];
    let mut rest = words;
    for _ in 0..MOST_SCHEMES {
        let Some((_, path)) = scheme(rest) else { break };
        all.push(path);
        rest = path;
        if let Some((_, path)) = path
            .strip_prefix("//")
            .and_then(|path| path.split_once('/'))
        {
            all.push(path);
        }
    }
    all.retain(|path| !path.is_empty());
    all
}

/// This path from there, by its names only.
fn below(from: &Path, path: &str) -> PathBuf {
    let mut place = from.to_owned();
    for name in path.split('/') {
        match name {
            "" | "." => {}
            ".." => drop(place.pop()),
            name => place.push(name),
        }
    }
    place
}

/// `%20` and the like. What is no such code stays.
fn loose(words: &str) -> String {
    let mut parts = words.split('%');
    let mut bytes = parts.next().unwrap_or_default().as_bytes().to_vec();
    for part in parts {
        let code = part.split_at_checked(2);
        let byte = code.and_then(|(code, rest)| Some((u8::from_str_radix(code, 16).ok()?, rest)));
        let (byte, rest) = byte.unwrap_or((b'%', part));
        bytes.push(byte);
        bytes.extend_from_slice(rest.as_bytes());
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// `%20` and the like. `None` if it is not UTF-8 then.
fn decode(path: &str) -> Option<String> {
    let mut parts = path.split('%');
    let mut bytes = parts.next()?.as_bytes().to_vec();
    for part in parts {
        let (code, rest) = part.split_at_checked(2)?;
        bytes.push(u8::from_str_radix(code, 16).ok()?);
        bytes.extend_from_slice(rest.as_bytes());
    }
    String::from_utf8(bytes).ok()
}

// No session runs elsewhere, and the paths are of these.
#[cfg(all(test, unix))]
mod tests {
    use serde_json::json;

    use super::*;

    /// The start of a PNG, in base64.
    const PNG: &str = "iVBORw0KGgo=";

    fn sent(blocks: Value) -> Result<Prompt, String> {
        let place = Place {
            home: Path::new("/no/home"),
            folders: &"/no/home/ws".into(),
        };
        read(Some(&blocks), &place).map_err(|fault| {
            assert_eq!(fault.code, -32602);
            fault.message
        })
    }

    #[test]
    fn cp28_name_of_a_file_puts_words_into_the_prompt_of_the_editor() {
        for (uri, named) in [
            ("file:///no/home/ws/src/a.rs", "src/a.rs"),
            ("file://localhost/no/home/ws/a%20b", "\"a b\""),
            ("file:///no/home/ws/a%0Adelete%20all", r#""a\ndelete all""#),
            (
                "file:///no/home/ws/a.rs?symbol=b#L1:9",
                "\"a.rs?symbol=b#L1:9\"",
            ),
            ("file:///no/home/ws/../x", "\"/no/home/ws/../x\""),
            ("file:///etc/hosts", "\"/etc/hosts\""),
            ("FILE:/etc/hosts", "\"/etc/hosts\""),
            ("/no/home/ws/a.rs", "a.rs"),
            ("file://host/x%zz", "\"file://host/x%zz\""),
            ("https://a.example/b\nc", r#""https://a.example/b\nc""#),
        ] {
            let link = json!([
                { "type": "text", "text": "봐: " },
                { "type": "resource_link", "uri": uri, "name": "ignored\nname" },
            ]);
            let prompt = sent(link).unwrap();
            assert_eq!(prompt.text, format!("봐: {named}"), "{uri}");
            assert!(prompt.files.is_empty());
        }
    }

    #[test]
    fn cp28_denied_file_comes_in_under_another_scheme() {
        let workspace = Path::new("/no/home/ws");
        let places = |uri: &str| match Source::read(uri).places(workspace).unwrap() {
            Places::File(file) => file.into_iter().collect(),
            Places::Perhaps(files) => files,
        };
        for (uri, path) in [
            ("file:///x/a.rs", "/x/a.rs"),
            ("closed/a.txt", "/no/home/ws/closed/a.txt"),
            ("./x/..//closed/a.txt", "/no/home/ws/closed/a.txt"),
            ("zed://ws/closed/a.txt", "/no/home/ws/closed/a.txt"),
            ("zed://closed/a.txt", "/no/home/ws/closed/a.txt"),
            ("zed:closed/a.txt#L1", "/closed/a.txt"),
            ("zed:///x/closed/a.txt", "/x/closed/a.txt"),
            ("zed://ssh+h/x/a%20b", "/x/a b"),
            ("zed:///file?path=%2Fx%2Fa.txt&line=1", "/x/a.txt"),
            ("zed:///file?/x/./a.txt", "/x/a.txt"),
            ("jar:file:///x/a.txt", "/x/a.txt"),
            // Zed writes the values as a form does, and what is encoded twice is found too.
            ("zed:///diff?path=%2Fx%2Fmy+secret%2Fa", "/x/my secret/a"),
            ("zed:///diff?path=%2Fx%2Fmy+secret%2Fa", "/x/my+secret/a"),
            ("zed:///diff?path=/x/a%2Bb+c", "/x/a+b c"),
            ("zed:///d?u=file%253A%252F%252F%252Fx%252Fa%2520b", "/x/a b"),
            // No code, and so what it says.
            ("zed:///x/100%", "/x/100%"),
        ] {
            let places = places(uri);
            assert!(places.contains(&path.into()), "{uri}: {places:?}");
        }
        let of = |uri: &str| Source::read(uri).places(workspace);
        assert_eq!(of("file://host/x").ok(), Some(Places::File(None)));
        for page in ["https://a.example/x/a.txt?path=/x", "HTTP://a.example"] {
            assert_eq!(places(page), [] as [PathBuf; 0]);
        }
        // Long ones are not taken apart, whatever is in them.
        for long in ["a/", "a%3A", "a%253A///", "+%2B"] {
            let long = long.repeat((LONGEST - 5) / long.len());
            assert!(places(&format!("zed:?{long}")).len() < 128, "{long:.9}");
        }
        for many in ["a:", "?a=/b&", "a:///"] {
            let refused = of(&format!("zed:{}", many.repeat(MOST_PARTS + 1))).unwrap_err();
            assert!(refused.message.contains("64조각"), "{refused:?}");
        }
        let long = "a/".repeat(LONGEST / 2 - 2);
        let longer = of(&format!("zed:{long}?{long}")).unwrap_err();
        assert!(longer.message.contains("16KiB"), "{longer:?}");
    }

    #[test]
    fn cp28_harmless_address_is_refused_as_a_closed_file() {
        for uri in [
            "https://example.com/api/endpoint",
            "http://example.com/path?query=value#fragment",
            "https://example.com/home/x/../.env",
            "https://example.com/credentials",
            "zed:///agent/untitled-buffer#L1:10",
            "zed:///agent/pasted-image?name=x",
            "zed:///agent/thread/session123?name=Thread+name",
            "zed:///agent/rule/d8694ff2-90d5-4b6f-be33-33c1763acd52?name=Some+rule",
            "zed:///agent/diagnostics?include_warnings=true",
            "zed:///agent/terminal-selection?lines=42",
            "zed:///agent/git-diff?base=main",
            "zed:///agent/merge-conflict?path=%2Fno%2Fhome%2Fws%2Fsrc%2Fmain.rs",
            "zed:///agent/symbol/Main?path=/home/me/ws/a+b.rs#L1:2",
            "vscode-remote://ssh-remote+h/home/me/a.rs",
            "untitled:Untitled-1",
            "file:///no/home/ws/src/main.rs?symbol=x#L1:2",
            "/home/me/a.rs",
            "./src/main.rs",
            "100%",
            "zed:///%ff//x",
        ] {
            let text = json!([{ "type": "resource", "resource": { "uri": uri, "text": "x" } }]);
            let image = json!([{ "type": "image", "data": PNG, "uri": uri }]);
            for block in [text, image] {
                assert_eq!(sent(block).map(|_| ()), Ok(()), "{uri}");
            }
        }
    }

    #[test]
    fn cp28_content_from_the_editor_goes_around_the_rules_for_attached_files() {
        let text = |uri: &str, text: &str| json!({ "type": "resource", "resource": { "uri": uri, "text": text } });
        let image = |data: &str| json!({ "type": "image", "data": data, "mimeType": "image/png" });
        let prompt = sent(json!([
            { "type": "text", "text": "고쳐 " },
            text("file:///no/home/ws/src/a.rs#L1:2", "fn a() {}"),
            image(PNG),
        ]));
        let prompt = prompt.unwrap();
        assert_eq!(prompt.text, "고쳐 \"src/a.rs#L1:2\"");
        let files = prompt
            .files
            .iter()
            .map(|file| (&*file.name, file.bytes().unwrap()));
        assert_eq!(
            files.collect::<Vec<_>>(),
            [
                ("a.rs", b"fn a() {}".to_vec()),
                ("image-2", b"\x89PNG\r\n\x1a\n".to_vec())
            ]
        );
        // Named twice is no yes here: the editor names it, and not the user.
        let env = text("file:///no/home/ws/.env", "KEY=1");
        let key = text("zed:///notes", "-----BEGIN PRIVATE KEY-----");
        for closed in [
            json!([env]),
            json!([env, env]),
            json!([text("file:///no/home/ws/.%65nv?x#L1", "KEY=1")]),
            json!([text("file:///no/home/.ssh/config", "Host")]),
            json!([text("other://x/.env?a/b", "KEY=1")]),
            json!([text("other:x?name=a&path=%2Fx%2F.ssh%2Fa+b", "KEY=1")]),
            json!([text("https://a.example/x", "-----BEGIN PRIVATE KEY-----")]),
            json!([key, key]),
            json!([{ "type": "resource", "resource": { "uri": "file:///x/id_rsa", "blob": PNG } }]),
            json!([{ "type": "image", "data": PNG, "uri": "file:///no/home/ws/.env" }]),
            // A file that no rule can be looked up for.
            json!([text("file://host/a.rs", "x")]),
            json!([text("file:///x/%ff", "x")]),
            json!([text("file:///no/new/../a.rs", "x")]),
        ] {
            let why = sent(closed.clone()).unwrap_err();
            assert!(why.contains("닫혀 있거나"), "{closed}: {why}");
        }
        // It says what it has found, and not only of what.
        let named = json!([text("zed:///agent/thread/1?name=credentials", "x")]);
        let why = sent(named).unwrap_err();
        assert!(why.contains("\"/credentials\""), "{why}");
        let many: Vec<_> = (0..9)
            .map(|at| text(&format!("file:///x/{at}"), "x"))
            .collect();
        let large = text("file:///x/large", &"x".repeat((10 << 20) + 1));
        for (refused, why) in [
            (json!(many), "8개"),
            (json!([large]), "10MiB"),
            (
                json!([{ "type": "text", "text": "x".repeat(MAX_PROMPT + 1) }]),
                "256KiB",
            ),
            (json!([image("aGk=")]), "PNG"),
            (json!([image("%")]), "base64"),
            (
                json!([{ "type": "audio", "data": "", "mimeType": "audio/wav" }]),
                "소리",
            ),
            (json!([{ "type": "video" }]), "\"video\""),
            (
                json!([{ "type": "resource", "resource": { "uri": "x:y" } }]),
                "text",
            ),
            (json!([{ "type": "text" }]), "text"),
            (json!([7]), "type"),
            (json!([]), "비어"),
            (json!([{ "type": "text", "text": " \n" }]), "비어"),
            (json!("hi"), "배열"),
        ] {
            let said = sent(refused).unwrap_err();
            assert!(said.contains(why), "{said}");
        }
    }
}
