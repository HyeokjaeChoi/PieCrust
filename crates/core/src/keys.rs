//! What the user reads before the key of a maker is put in, the same in every UI, and the command
//! that does it. The user runs that in a terminal, or puts the key into the field of the window,
//! which hands it to the same store (ADR 0028). No channel ever carries a key.

use piecrust_policy::makers::Maker;

/// The name of PieCrust's entries in the credential store.
pub const SERVICE: &str = "PieCrust";

/// In a list, beside a maker that nobody has used with a real key.
pub const UNTRIED: &str = "진짜 key로 확인하기 전";

/// What no document says of a server that the user has written down.
pub const OWN: &str = "그 서버가 받은 것으로 무엇을 하는지, 스스로 웹을 검색하는지 PieCrust는 알 수 \
                       없습니다. 믿는 서버만 적으세요.";

/// Asks for the key and puts it in.
pub fn command(maker: &Maker) -> String {
    let account = maker.account();
    if cfg!(target_os = "linux") {
        format!("secret-tool store --label={SERVICE} service {SERVICE} account {account}")
    } else {
        format!("security add-generic-password -s {SERVICE} -a {account} -T \"\" -w")
    }
}

/// The same where a key may be there already. `secret-tool` replaces it. `security` puts none beside
/// an old one, and with `-U` the old one would keep the list of who may read it.
pub fn command_again(maker: &Maker) -> String {
    let (account, put) = (maker.account(), command(maker));
    if cfg!(target_os = "linux") {
        put
    } else {
        format!("security delete-generic-password -s {SERVICE} -a {account} && {put}")
    }
}

/// The command, and what else there is to know of it.
pub fn how(maker: &Maker) -> String {
    let (command, about) = (command(maker), about(maker));
    format!("터미널에서 이 명령을 실행하세요.\n{command}\n{about}")
}

/// What to know of the command.
#[cfg(not(target_os = "linux"))]
pub fn about(_maker: &Maker) -> String {
    "명령이 key를 물으면 붙여 넣고 Enter를 누르세요. 입력한 글자는 보이지 않습니다.\n-T를 비워 \
     두면 `security`까지 모든 프로그램이 key를 읽기 전에 사용자에게 묻습니다."
        .to_owned()
}

/// What to know of the command.
#[cfg(target_os = "linux")]
pub fn about(maker: &Maker) -> String {
    format!(
        "명령이 key를 물으면 붙여 넣으세요. 이 시스템의 Secret Service에 들어갑니다.\nsecret-tool이나 \
         Secret Service가 없으면 Ubuntu에서는: sudo apt install libsecret-tools gnome-keyring\nSecret \
         Service를 둘 수 없는 시스템이면 파일에 넣으세요. 이 명령은 입력을 기다리고, 입력한 것을 \
         화면에 보이지 않습니다:\n(umask 077; mkdir -p ~/.local/share/piecrust; read -rs key; echo \
         \"$key\" > ~/.local/share/piecrust/{})\n그러면 key가 평문으로 남습니다. 세션 밖에서 실행하는 \
         모든 프로그램이 읽을 수 있고 백업에도 들어갑니다. 이 파일은 답하는 Secret Service가 없을 \
         때만 씁니다.",
        maker.account().replace('/', "%2F")
    )
}

/// Who gets what the user sends with this key, as the maker's own documents say it, and then how
/// to put it in. Each part with its title.
pub fn page(maker: &Maker) -> Vec<(&'static str, String)> {
    let put_in = format!(
        "{}\n대화의 `!`와 내장 터미널은 샌드박스 안이니 다른 터미널에서 하세요. 넣은 뒤 세션을 \
         끝내고 다시 열면 이곳의 모델이 목록에 나옵니다.",
        how(maker)
    );
    if let Some(own) = maker.own {
        return vec![
            ("받는 곳", own.address.to_owned()),
            ("직접 적은 서버", OWN.to_owned()),
            ("API key 넣기", put_in),
        ];
    }
    let terms = &maker.terms;
    // Silence is no promise.
    let said = |words: Option<&str>| words.unwrap_or("문서에서 찾지 못함").to_owned();
    let mut parts = vec![
        ("받는 곳", format!("{} ({})", maker.name, maker.host)),
        ("나라", said(terms.place)),
        ("보관 기간", said(terms.kept)),
        ("모델 학습", said(terms.training)),
        ("약관의 제한", said(terms.limits)),
        (
            "출처",
            format!("{}에 읽음: {}", terms.read, terms.sources.join(", ")),
        ),
    ];
    if !maker.tried {
        parts.push(("상태", format!("{UNTRIED}입니다. 되지 않을 수 있습니다")));
    }
    parts.push(("API key 넣기", put_in));
    parts
}

#[cfg(test)]
mod tests {
    use piecrust_policy::makers::{MAKERS, MINIMAX, Maker, Terms, own};

    use super::{UNTRIED, command, page};

    /// The user puts a key in for an address without reading which, or that nobody knows the server.
    #[test]
    fn cp30_key_page_of_an_own_server_looks_like_that_of_a_company() {
        let file = "[servers.a]\nurl = 'https://llm.example.com/v1'\nkey = true\n\
                    [servers.a.models.m]\ncontext = 2\nanswer = 1\n";
        let servers = own::parse(file).unwrap();
        let [own] = &*servers else {
            panic!("{servers:?}");
        };
        let parts = page(own);
        let [address, unknown, key] = &*parts else {
            panic!("{parts:?}");
        };
        assert_eq!(
            *address,
            ("받는 곳", "https://llm.example.com/v1".to_owned())
        );
        assert_eq!(unknown.0, "직접 적은 서버");
        assert!(unknown.1.contains("알 수 없습니다"), "{}", unknown.1);
        assert!(key.0 == "API key 넣기" && key.1.contains(&command(own)));
        assert!(command(own).contains(" llm:https://llm.example.com/v1"));
    }

    /// Silence of the documents looks like a promise, or what they say is missing.
    #[test]
    fn cp30_key_page_says_what_no_document_says() {
        let text = |maker: &Maker, title: &str| {
            let mut parts = page(maker).into_iter();
            parts.find(|part| part.0 == title).map(|part| part.1)
        };
        for maker in MAKERS {
            let terms = &maker.terms;
            for (title, words) in [
                ("나라", terms.place),
                ("보관 기간", terms.kept),
                ("모델 학습", terms.training),
                ("약관의 제한", terms.limits),
            ] {
                let words = words.or(Some("문서에서 찾지 못함"));
                assert_eq!(text(maker, title).as_deref(), words, "{}", maker.id);
            }
            let to = text(maker, "받는 곳").unwrap();
            assert!(to.contains(maker.name) && to.contains(maker.host), "{to}");
            let sources = text(maker, "출처").unwrap();
            assert!(!terms.sources.is_empty() && sources.contains(terms.read));
            assert!(terms.sources.iter().all(|source| sources.contains(source)));
            let untried = text(maker, "상태").is_some_and(|text| text.contains(UNTRIED));
            assert_eq!(untried, !maker.tried, "{}", maker.id);
            assert!(
                text(maker, "API key 넣기")
                    .unwrap()
                    .contains(&command(maker))
            );
        }

        let silent = Maker {
            refusal_fee: None,
            terms: Terms {
                place: None,
                kept: None,
                training: None,
                limits: None,
                sources: &["maker.example/terms"],
                read: "2026-12-26",
            },
            ..MINIMAX
        };
        for title in ["나라", "보관 기간", "모델 학습", "약관의 제한"] {
            let said = text(&silent, title);
            assert_eq!(said.as_deref(), Some("문서에서 찾지 못함"), "{title}");
        }
    }
}
