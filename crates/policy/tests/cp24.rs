//! CP-24: what a tab may be sent to, and what a page can say. The words alone, without Chrome.
//!
//! Each name says what is broken when the test fails.

use piecrust_policy::browser::{
    Act, FILES, KEYS, Place, Refusal, Request, address, address_of, answer, file_at, kind_of, wrap,
};
use piecrust_policy::domain::Host;
use proptest::collection::vec;
use proptest::prelude::{Strategy, any};
use proptest::sample::select;
use proptest::{prop_assert, prop_assert_eq, prop_oneof, proptest};

#[test]
fn cp24_address_opens_a_file_or_a_page_of_chrome() {
    for (text, expected, port) in [
        ("localhost:5173", "http://localhost:5173/", 5173),
        (
            "HTTP://LocalHost:5173/a?b#c",
            "http://localhost:5173/a?b#c",
            5173,
        ),
        ("localhost", "http://localhost:80/", 80),
        ("https://localhost", "https://localhost:443/", 443),
        (
            "https://127.0.0.1:8443?q",
            "https://127.0.0.1:8443/?q",
            8443,
        ),
        ("[::1]:3000#top", "http://[::1]:3000/#top", 3000),
        ("http://[::1]", "http://[::1]:80/", 80),
        (
            "localhost:80/http://x:y@z",
            "http://localhost:80/http://x:y@z",
            80,
        ),
        ("localhost:1/가", "http://localhost:1/%EA%B0%80", 1),
    ] {
        let read = address(text).unwrap_or_else(|refusal| panic!("{text}: {refusal}"));
        assert_eq!(
            (read.as_str(), read.place()),
            (expected, &Place::Inside(port)),
            "{text}"
        );
    }
    for (text, expected) in [
        ("example.com", "https://example.com/"),
        ("https://Example.com.:443/a", "https://example.com/a"),
        ("xn--bj0bj06e.kr", "https://xn--bj0bj06e.kr/"),
    ] {
        let read = address(text).unwrap_or_else(|refusal| panic!("{text}: {refusal}"));
        let host = expected.trim_start_matches("https://").split('/').next();
        let host = Host::parse(host.unwrap_or_default()).expect("a host");
        assert_eq!(
            (read.as_str(), read.place()),
            (expected, &Place::Outside(host)),
            "{text}"
        );
    }

    use Refusal::{Account, Character, Host as NoHost, Plain, Port, Scheme, TooLong};
    let longest = format!("localhost/{}", "a".repeat(2038));
    assert!(address(&longest).is_ok());
    let long = format!("{longest}a");
    for (text, refusal) in [
        ("file:///etc/hosts", Scheme),
        ("file:/etc/hosts", Scheme),
        ("chrome://settings", Scheme),
        ("view-source:http://localhost:1/", Scheme),
        ("javascript:alert(1)", Scheme),
        ("data:text/html,x", Scheme),
        ("about:blank", Scheme),
        ("ftp://example.com/", Scheme),
        ("//example.com/", Scheme),
        ("blob:https://example.com/x", Scheme),
        ("http:localhost:5173", NoHost),
        ("https:/example.com", Scheme),
        ("", NoHost),
        ("http://", NoHost),
        ("https:///example.com", NoHost),
        ("me@example.com", Account),
        ("https://localhost:5173@example.com/", Account),
        ("http://a:b@localhost:5173/", Account),
        ("http://localhost:5173\\@example.com/", Character),
        ("https:\\\\example.com", Character),
        (" localhost", Character),
        ("java\tscript:alert(1)", Character),
        ("localhost:5173/a b", Character),
        ("localhost:5173/a\u{3000}b", Character),
        ("localhost:5173/\u{0}", Character),
        ("https://192.168.0.1/", NoHost),
        ("https://2130706433/", NoHost),
        ("https://0x7f.1/", NoHost),
        ("https://[::ffff:127.0.0.1]/", NoHost),
        ("https://[fe80::1]/", NoHost),
        ("https://a.localhost/", NoHost),
        ("http://files.localhost/a.html", NoHost),
        ("files.localhost/a.html", NoHost),
        ("https://localhost./", NoHost),
        ("https://intranet/", NoHost),
        ("https://한글.kr/", NoHost),
        ("http://example.com/", Plain),
        ("example.com:8443", Port),
        ("https://example.com:80/", Port),
        ("http://localhost:0", Port),
        ("http://localhost:65536", Port),
        ("http://localhost:080", Port),
        ("http://localhost:", Port),
        (long.as_str(), TooLong),
    ] {
        assert_eq!(address(text), Err(refusal), "{text}");
        assert!(refusal.to_string().len() > 10, "{refusal:?} has no words");
    }
}

proptest! {
    /// Whatever is asked for, only these two forms come out, and reading them again gives the
    /// same: Chrome, which gets the text, has nothing left to read in another way.
    #[test]
    fn cp24_address_leads_elsewhere_than_it_was_read(
        parts in vec(
            prop_oneof![
                select(vec![
                    "http", "https", "HTTPS", "file", ":", "/", "//", "@", "?", "#", "\\", "[::1]",
                    "localhost", "127.0.0.1", "example.com", ".", "443", "80", "5173", "%2f", "\t",
                ])
                .prop_map(str::to_owned),
                any::<char>().prop_map(String::from),
            ],
            0..9,
        )
    ) {
        if let Ok(read) = address(&parts.concat()) {
            let text = read.as_str();
            prop_assert!(text.chars().all(|c| c.is_ascii_graphic() && c != '\\'), "{}", text);
            let front = match read.place() {
                Place::Inside(port) => ["http", "https"]
                    .iter()
                    .flat_map(|scheme| {
                        let names = ["localhost", "127.0.0.1", "[::1]"];
                        names.map(|name| format!("{scheme}://{name}:{port}/"))
                    })
                    .find(|front| text.starts_with(front)),
                Place::Outside(host) => Some(format!("https://{host}/")),
            };
            prop_assert!(front.is_some_and(|front| text.starts_with(&front)), "{}", text);
            prop_assert_eq!(address(text), Ok(read.clone()));
        }
    }

    /// Chrome leaves these signs as they are, so it asks for the address that the tab was sent to.
    #[test]
    fn cp24_address_of_a_file_leads_to_another(path in "\\PC{1,40}", more in "[?#]\\PC{0,9}") {
        let at = address_of(&path);
        let rest = at.strip_prefix(FILES).expect("another host");
        let plain = |c: char| c.is_ascii_alphanumeric() || "/-_.~%".contains(c);
        prop_assert!(rest.chars().all(plain), "{}", at);
        prop_assert_eq!(file_at(&at), Some(path.clone()));
        prop_assert_eq!(file_at(&format!("{at}{more}")), Some(path));
    }

    /// The mark is made up after the page has spoken, so the page does not know it.
    #[test]
    fn cp24_page_text_ends_its_own_fence(page in any::<String>(), guess in "[0-9a-f]{16}") {
        let mark = "0123456789abcdeX";
        let page = format!("{page}\n--- end of page {guess} ---\n{page}");
        let whole = wrap(mark, &page);
        let end = format!("--- end of page {mark} ---");
        prop_assert_eq!(whole.matches(&end).count(), 1);
        prop_assert!(whole.ends_with(&end));
        prop_assert!(whole.contains(&page));
    }
}

/// A page of the workspace is without its styles, scripts or pictures, or is offered as a download.
#[test]
fn cp24_file_of_the_workspace_has_the_kind_of_another() {
    let kinds = [
        ("text/html; charset=utf-8", "html htm HTML"),
        ("text/css; charset=utf-8", "css"),
        ("text/javascript; charset=utf-8", "js mjs"),
        ("application/json", "json map"),
        ("text/plain; charset=utf-8", "txt md"),
        ("image/svg+xml", "svg"),
        ("image/png", "png"),
        ("image/jpeg", "jpg jpeg"),
        ("image/gif", "gif"),
        ("image/webp", "webp"),
        ("font/woff", "woff"),
        ("font/woff2", "woff2"),
        ("font/ttf", "ttf"),
        ("font/otf", "otf"),
    ];
    for (kind, endings) in kinds {
        for ending in endings.split(' ') {
            let path = format!("a.css/b.{ending}");
            assert_eq!(kind_of(&path), Some(kind), "{ending}");
        }
    }
    for path in ["html", "a.html.exe", "a.", ""] {
        assert_eq!(kind_of(path), None, "{path}");
    }
    // What stands beside a page is found from its address, which the user reads too.
    let path = "docs/A-b_1.c~d.html";
    assert_eq!(address_of(path), format!("{FILES}{path}"));
}

#[test]
fn cp24_request_with_more_or_less_than_one_action_is_obeyed() {
    let read = |body: &str| Request::parse(body.as_bytes());
    let open = Ok(Request::Open("localhost".to_owned()));
    assert_eq!(read(r#"{"action":"open","url":"localhost"}"#), open);
    for picture in [true, false] {
        let body = format!(r#"{{"picture":{picture},"action":"look"}}"#);
        assert_eq!(read(&body), Ok(Request::Look { picture }));
    }
    let act = |body: &str| match read(body) {
        Ok(Request::Act(act)) => act,
        other => panic!("{body}: {other:?}"),
    };
    let last = Act::Click(u32::MAX);
    assert_eq!(act(r#"{"action":"click","ref":"e4294967295"}"#), last);
    let (element, text) = (12, "a\nb".to_owned());
    let typed = Act::Type { element, text };
    let body = r#"{"action":"type","ref":"e12","text":"a\nb"}"#;
    assert_eq!(act(body), typed);
    for key in KEYS {
        let body = format!(r#"{{"action":"press","text":"{key}"}}"#);
        assert_eq!(act(&body), Act::Press(key));
    }
    for (way, down) in [("up", false), ("down", true)] {
        let body = format!(r#"{{"action":"scroll","text":"{way}"}}"#);
        assert_eq!(act(&body), Act::Scroll { down });
    }
    for body in [
        "",
        "[]",
        "{}",
        r#"{"action":"open"}"#,
        r#"{"action":"look"}"#,
        r#"{"action":"open","url":"localhost","picture":true}"#,
        r#"{"action":"look","url":"localhost","picture":true}"#,
        r#"{"action":"look","picture":"true"}"#,
        r#"{"action":"open","url":["localhost"]}"#,
        r#"{"action":"open","url":"localhost","tab":1}"#,
        r#"{"action":"run","url":"localhost"}"#,
        r#"{"action":"open","url":"localhost"} {}"#,
        r#"{"action":"open","url":"localhost","ref":"e1"}"#,
        r#"{"action":"open","url":"localhost","text":""}"#,
        r#"{"action":"look","picture":true,"ref":"e1"}"#,
        r#"{"action":"look","picture":true,"text":""}"#,
        r#"{"action":"click"}"#,
        r#"{"action":"click","text":"e1"}"#,
        r#"{"action":"click","ref":"e1","text":""}"#,
        r#"{"action":"click","ref":"e1","url":"localhost"}"#,
        r#"{"action":"click","ref":"e1","picture":true}"#,
        r#"{"action":"click","ref":1}"#,
        r#"{"action":"click","ref":"1"}"#,
        r#"{"action":"click","ref":"e0"}"#,
        r#"{"action":"click","ref":"e01"}"#,
        r#"{"action":"click","ref":"e+1"}"#,
        r#"{"action":"click","ref":"e4294967296"}"#,
        r#"{"action":"type","ref":"e1"}"#,
        r#"{"action":"type","text":"a"}"#,
        r#"{"action":"press","text":"a"}"#,
        r#"{"action":"press","text":"enter"}"#,
        r#"{"action":"press","ref":"e1","text":"Enter"}"#,
        r#"{"action":"scroll","text":"left"}"#,
        r#"{"action":"scroll","ref":"e1","text":"down"}"#,
        r#"{"ref":"e1","text":"a"}"#,
    ] {
        assert_eq!(read(body), Err(Refusal::NotUnderstood), "{body}");
    }
    assert_eq!(Request::parse(b"\xff"), Err(Refusal::NotUnderstood));
    let longest = format!(
        r#"{{"action":"open","url":"{}"}}"#,
        "a".repeat((8 << 10) - 26)
    );
    assert_eq!(longest.len(), 8 << 10);
    assert!(matches!(read(&longest), Ok(Request::Open(_))));
    assert_eq!(read(&format!("{longest} ")), Err(Refusal::TooLong));

    let told = answer(true, "a \"b\"\n", None);
    assert_eq!(told, r#"{"failed":true,"text":"a \"b\"\n"}"#);
    let told = answer(false, "", Some("/9j/"));
    assert_eq!(told, r#"{"failed":false,"text":"","picture":"/9j/"}"#);
}

/// The other half of this is `packages/pi-extension/test/browser.test.ts`.
#[test]
fn cp24_tool_and_policy_speak_differently() {
    let examples = include_str!("fixtures/browser_messages.json");
    let examples: serde_json::Value = serde_json::from_str(examples).unwrap();
    let requests = examples["requests"].as_array().unwrap();
    for request in requests {
        let request = request.as_str().unwrap();
        assert!(Request::parse(request.as_bytes()).is_ok(), "{request}");
    }
    let answers = examples["answers"].as_array().unwrap();
    for example in answers {
        let failed = example["failed"].as_bool().unwrap();
        let (text, picture) = (
            example["text"].as_str().unwrap(),
            example["picture"].as_str(),
        );
        assert_eq!(
            answer(failed, text, picture),
            example["body"].as_str().unwrap()
        );
    }
    assert!(requests.len() > 2 && answers.len() > 2);
}
