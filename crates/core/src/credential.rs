//! The key that the user has put into the field of the window, on its way to the credential store
//! of the system (ADR 0028). Here is what a key may be, and the lines that `security` is told.

use std::fmt;
use std::hint::black_box;

use piecrust_policy::makers::Maker;

use crate::keys::SERVICE;

/// Longer than the key of any maker. With the longest name a line stays far from [`MAX_LINE`].
pub const MAX_KEY: usize = 1024;
const MAX_ACCOUNT: usize = 1024;
/// `security -i` reads at most 4095 bytes at once. What is behind them it takes for the next
/// command, so half a key would be stored and the rest of it would be run.
const MAX_LINE: usize = 4000;

/// How the keys of some makers begin, as the makers themselves say it.
const BEGINNINGS: [(&str, &str); 4] = [
    ("sk-ant-", "Anthropic"),
    ("sk-or-", "OpenRouter"),
    ("xai-", "xAI"),
    ("AIza", "Google"),
];

/// Bytes that nothing shows, and that are overwritten when they go.
pub struct Secret(Vec<u8>);

impl Secret {
    /// **For the credential store alone.**
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(..)")
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.0.fill(0);
        // Or the compiler would leave out what nobody reads.
        black_box(&self.0);
    }
}

/// What the user has typed or pasted, as the key of this maker. Else why it cannot be one, and no
/// part of it is in the words.
pub fn key(typed: &str, maker: &Maker) -> Result<Secret, String> {
    // Before the blanks go: the field holds one letter more than a key has, and cuts the rest.
    if typed.len() > MAX_KEY {
        return Err(format!(
            "API key가 아닙니다. {MAX_KEY}자보다 깁니다. key만 복사했는지 확인하세요."
        ));
    }
    let typed = typed.trim();
    if typed.is_empty() {
        return Err("API key를 붙여 넣으세요.".to_owned());
    }
    if !typed.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(
            "API key가 아닙니다. 빈칸이나 영문이 아닌 글자가 있습니다. key만 복사했는지 확인하세요."
                .to_owned(),
        );
    }
    // A server of the user's own may pass on to anybody, and take any key.
    let other = (maker.own.is_none())
        .then(|| {
            BEGINNINGS
                .iter()
                .find(|(beginning, _)| typed.starts_with(beginning))
        })
        .flatten()
        .filter(|(_, name)| *name != maker.name);
    match other {
        Some((_, name)) => Err(format!(
            "{name}의 API key로 보입니다. 저장하면 {}에 보내게 되므로 저장하지 않았습니다.",
            maker.name
        )),
        None => Ok(Secret(typed.into())),
    }
}

/// Whether this can be the name of an entry. Nothing in it means anything to `security -i`, which
/// takes quotes, backslashes and spaces for its own, and no address has any of them.
pub fn is_account(account: &str) -> bool {
    (1..=MAX_ACCOUNT).contains(&account.len())
        && !account.starts_with('-')
        && account
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-._~/:[]".contains(&byte))
}

/// The line that puts the key into the Keychain, for the standard input of `security -i`. With
/// `-T ""` no program is on the list of those that read it unasked, `security` neither. Nothing if
/// it were more than one plain line.
pub fn put(account: &str, key: &Secret) -> Option<Secret> {
    if !is_account(account) {
        return None;
    }
    let head = format!("add-generic-password -s \"{SERVICE}\" -a \"{account}\" -T \"\" -X ");
    let length = head.len() + 2 * key.0.len() + 1;
    if key.0.is_empty() || length > MAX_LINE {
        return None;
    }
    // Of its full size at once: a vector that grows leaves what it had behind.
    let mut line = Vec::with_capacity(length);
    line.extend_from_slice(head.as_bytes());
    for byte in &key.0 {
        for half in [byte >> 4, byte & 15] {
            line.push(match half {
                0..=9 => b'0' + half,
                _ => b'a' + half - 10,
            });
        }
    }
    line.push(b'\n');
    Some(Secret(line))
}

/// The line that takes the entry out of the Keychain.
pub fn take_out(account: &str) -> Option<Secret> {
    is_account(account).then(|| {
        let line = format!("delete-generic-password -s \"{SERVICE}\" -a \"{account}\"\n");
        Secret(line.into_bytes())
    })
}

#[cfg(test)]
mod tests {
    use piecrust_policy::makers::{MAKERS, own};
    use proptest::prelude::*;

    use super::*;

    /// What `security -i` makes of its standard input, as `readline.c` and `split_line` of Apple's
    /// Security project do it: pieces of 4095 bytes at most, a line that has not ended is lost, and
    /// in a line quotes hold together and a backslash takes the next byte as it is.
    fn commands(input: &[u8]) -> Vec<Vec<String>> {
        let mut commands = Vec::new();
        let mut piece = Vec::new();
        for byte in input {
            if *byte != b'\n' {
                piece.push(*byte);
            }
            if *byte == b'\n' || piece.len() == 4095 {
                commands.push(words(&std::mem::take(&mut piece)));
            }
        }
        commands
    }

    fn words(line: &[u8]) -> Vec<String> {
        let mut words: Vec<Vec<u8>> = Vec::new();
        let (mut open, mut quote, mut plain) = (false, None, false);
        for byte in line {
            let taken = std::mem::take(&mut plain);
            match byte {
                _ if taken => {}
                b'\\' => {
                    plain = true;
                    if !open {
                        words.push(Vec::new());
                        open = true;
                    }
                    continue;
                }
                byte if quote == Some(*byte) => {
                    (quote, open) = (None, false);
                    continue;
                }
                _ if quote.is_some() => {}
                b'"' | b'\'' => {
                    quote = Some(*byte);
                    if !open {
                        words.push(Vec::new());
                        open = true;
                    }
                    continue;
                }
                b' ' | b'\t' => {
                    open = false;
                    continue;
                }
                _ => {}
            }
            if !open {
                words.push(Vec::new());
                open = true;
            }
            words.last_mut().unwrap().push(*byte);
        }
        let text = |word| String::from_utf8(word).unwrap();
        words.into_iter().map(text).collect()
    }

    fn hex(text: &str) -> String {
        text.bytes().map(|byte| format!("{byte:02x}")).collect()
    }

    proptest! {
        /// A key or a name that ends the line early stores a part of the key, or runs the rest.
        #[test]
        fn cp10_key_or_name_is_more_than_one_command_to_security(
            typed in "([ -~]{0,40}|[!-~]{1,1100}|\\PC{0,20})",
            account in "([a-zA-Z0-9._~/:\\[\\]-]{1,60}|[a-z/ \"'\\\\\\n-]{1,8}|[a-z/]{900,1100})",
        ) {
            let Ok(key) = key(&typed, MAKERS[0]) else {
                return Ok(());
            };
            let typed = typed.trim();
            let plain = |text: &str| text.bytes().all(|byte| {
                byte.is_ascii_graphic() && !b"\"'\\".contains(&byte)
            });
            match put(&account, &key) {
                Some(line) => prop_assert_eq!(commands(line.bytes()), [vec![
                    "add-generic-password".to_owned(), "-s".into(), "PieCrust".into(),
                    "-a".into(), account.clone(), "-T".into(), String::new(),
                    "-X".into(), hex(typed),
                ]]),
                None => prop_assert!(!plain(&account) || !is_account(&account)),
            }
            if let Some(line) = take_out(&account) {
                prop_assert_eq!(commands(line.bytes()), [[
                    "delete-generic-password", "-s", "PieCrust", "-a", &account,
                ]]);
            }
        }
    }

    /// The longest of both, which a random one hardly ever is, and the names that there are.
    #[test]
    fn cp10_longest_key_is_cut_or_a_maker_cannot_be_named() {
        let key = Secret(vec![b'k'; MAX_KEY]);
        let line = put(&"a".repeat(MAX_ACCOUNT), &key).unwrap();
        let commands = commands(line.bytes());
        let [command] = &*commands else {
            panic!("{} commands", commands.len());
        };
        assert_eq!(command.last(), Some(&hex(&"k".repeat(MAX_KEY))));
        let file = "[servers.a]\nurl = 'https://llm.example.com/~me/v1'\nkey = true\n\
                    [servers.a.models.m]\ncontext = 2\nanswer = 1\n\
                    [servers.b]\nurl = 'http://[::1]:8080/v1'\nkey = true\n\
                    [servers.b.models.n]\ncontext = 2\nanswer = 1\n";
        let own = own::parse(file).unwrap();
        for maker in MAKERS.into_iter().chain(&own) {
            assert!(put(&maker.account(), &key).is_some(), "{}", maker.account());
        }
        // `secret-tool` gets the name as an argument, where this would be an option.
        assert!(!is_account("-a"));
    }

    /// The key of one maker goes to another, or what is no key takes the place of one.
    #[test]
    fn cp10_field_takes_what_is_no_key_of_this_maker() {
        let named = |name: &str| MAKERS.into_iter().find(|maker| maker.name == name).unwrap();
        for (beginning, whose) in BEGINNINGS {
            // The table names them as the field does.
            let whose = named(whose);
            let typed = format!("{beginning}FAKE-0123");
            for maker in MAKERS {
                let said = key(&typed, maker).map(drop);
                assert_eq!(said.is_ok(), maker.name == whose.name, "{}", maker.name);
                if let Err(why) = said {
                    assert!(why.contains(whose.name) && !why.contains("FAKE"), "{why}");
                }
            }
        }
        let [maker, ..] = MAKERS;
        for typed in [
            "",
            " \n",
            "a b",
            "a\nb",
            "a\u{200b}b",
            "한글",
            &"k".repeat(MAX_KEY + 1),
        ] {
            assert!(key(typed, maker).is_err(), "{typed:?}");
        }
        // What a copied line brings along is no part of the key.
        assert_eq!(key(" \tFAKE-1\r\n", maker).unwrap().bytes(), b"FAKE-1");
        // A gateway of the user's own takes the key of whom it likes.
        let file = "[servers.a]\nurl = 'https://llm.example.com/v1'\nkey = true\n\
                    [servers.a.models.m]\ncontext = 2\nanswer = 1\n";
        let own = own::parse(file).unwrap();
        assert!(own.iter().all(|maker| key("sk-ant-FAKE", maker).is_ok()));
    }

    #[test]
    fn cp10_key_is_in_the_debug_text() {
        let key = key("FAKE-KEY", MAKERS[0]).unwrap();
        let line = put("anthropic-api-key", &key).unwrap();
        assert_eq!(format!("{key:?} {line:#?}"), "Secret(..) Secret(..)");
    }
}
