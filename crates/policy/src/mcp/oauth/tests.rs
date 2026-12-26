//! What a server and a login server may try, told apart from what an honest one says.

use super::{
    Answer, Attempt, Challenge, Client, ClientId, Entry, Issuer, MAX_ENTRY, Refused, Resource,
    Scope, Server, Url, challenge, error_code, granted, registered, registration, resource,
    resource_places, server, server_places, wanted,
};
use crate::mcp::Address;

const LOGIN: &str = "https://login.example";
const HONEST: &str = r#"{"issuer":"https://login.example",
    "authorization_endpoint":"https://login.example/authorize",
    "token_endpoint":"https://login.example/token",
    "registration_endpoint":"https://login.example/register",
    "revocation_endpoint":"https://login.example/revoke",
    "code_challenge_methods_supported":["plain","S256"],
    "authorization_response_iss_parameter_supported":true,
    "scopes_supported":["read","offline_access"]}"#;

fn address(text: &str) -> Address {
    Address::parse(text).unwrap()
}

fn url(text: &str) -> Url {
    Url::parse(text).unwrap()
}

fn issuer(text: &str) -> Issuer {
    Issuer::parse(text).unwrap()
}

fn scope(text: &str) -> Scope {
    Scope::parse(text).unwrap()
}

/// The document of the server at `https://mcp.example/a/mcp`, found at this path.
fn found(at: &str, name: &str) -> Result<Resource, Refused> {
    let body = format!(r#"{{"resource":"{name}","authorization_servers":["{LOGIN}"]}}"#);
    let ours = address("https://mcp.example/a/mcp");
    resource(
        &body,
        &ours,
        &url(&format!("https://mcp.example{at}")),
        None,
    )
}

fn attempt() -> Attempt {
    Attempt {
        server: server(HONEST, &issuer(LOGIN)).unwrap(),
        resource: found(
            "/.well-known/oauth-protected-resource/a/mcp",
            "https://mcp.example/a/mcp",
        )
        .unwrap(),
        client: ClientId::parse("client 1".replace(' ', "&").as_str()).unwrap(),
        redirect: "http://127.0.0.1:5/callback".to_owned(),
        scope: scope("read write"),
    }
}

fn tokens(body: &str) -> super::Granted {
    granted(body).unwrap_or_else(|refused| panic!("{refused}"))
}

fn entry() -> Entry {
    let body = r#"{"access_token":"A-1","token_type":"bearer","expires_in":3600,
        "refresh_token":"R-1"}"#;
    Entry::new(&attempt(), tokens(body), 1000)
}

#[test]
fn cp22_challenge_is_read_otherwise_than_written() {
    let read = |value: &str| challenge([value]);
    let of = |metadata: Option<&str>, words: Option<&str>, wants_more| Challenge {
        metadata: metadata.map(str::to_owned),
        scope: words.map(scope),
        wants_more,
    };
    let there = Some("https://mcp.example/doc");
    for value in [
        r#"Bearer resource_metadata="https://mcp.example/doc", scope="b a""#,
        r#"bearer  Resource_Metadata = "https://mcp.example/doc" ,scope="b a",error=other"#,
        r#"Basic realm="Bearer scope=\"x\", y", Bearer scope="b a", resource_metadata="https://mcp.example/doc""#,
        r#"Negotiate dGVzdA==, Bearer scope="b a", resource_metadata=https://mcp.example/doc, Basic scope="c""#,
    ] {
        assert_eq!(read(value), of(there, Some("a b"), false), "{value}");
    }
    let more = r#"Bearer error="insufficient_scope", scope="write""#;
    assert_eq!(read(more), of(None, Some("write"), true));
    assert_eq!(
        challenge(["Basic realm=x", more]),
        of(None, Some("write"), true)
    );
    // Nothing is guessed.
    for value in [
        "",
        "Basic scope=\"a\"",
        "Bearer",
        "Bearer scope=\"a",
        "Bearer scope=\"a\", scope=\"b\"",
        "Bearer scope=\"a\\\"b\"",
        "Bearer (scope=a)",
        &format!("Bearer scope=a, x={}", "y".repeat(8192)),
    ] {
        assert_eq!(read(value), Challenge::default(), "{value}");
    }
    let long = |length| format!("{:length$}", "Bearer scope=a");
    assert_eq!(read(&long(8192)), of(None, Some("a"), false));
    assert_eq!(read(&long(8193)), Challenge::default());
}

#[test]
fn cp22_document_is_looked_for_at_another_host() {
    let places = |ours: &str, named: Option<&str>| {
        let challenge = Challenge {
            metadata: named.map(str::to_owned),
            ..Challenge::default()
        };
        let places = resource_places(&address(ours), &challenge);
        places.iter().map(Url::to_string).collect::<Vec<_>>()
    };
    let known = [
        "https://mcp.example/.well-known/oauth-protected-resource/a/mcp",
        "https://mcp.example/.well-known/oauth-protected-resource",
    ];
    let long = |length| Url::parse(&format!("{:a<length$}", "https://mcp.example/"));
    assert!(long(2048).is_some() && long(2049).is_none());
    let ours = "https://mcp.example/a/mcp";
    assert_eq!(places(ours, None), known);
    assert_eq!(places("https://mcp.example", None), known[1..]);
    let named = "https://mcp.example/doc?x=1";
    assert_eq!(places(ours, Some(named)), [&[named], &known[..]].concat());
    assert_eq!(places(ours, Some(known[0])), known);
    for elsewhere in [
        "https://other.example/doc",
        "http://mcp.example/doc",
        "https://mcp.example:8443/doc",
        "https://127.0.0.1/doc",
        "https://169.254.169.254/latest/meta-data/",
        "https://mcp.example@other.example/doc",
        "/doc",
    ] {
        assert_eq!(places(ours, Some(elsewhere)), known, "{elsewhere}");
    }
    let places = |text| {
        let places = server_places(&issuer(text));
        places.iter().map(Url::to_string).collect::<Vec<_>>()
    };
    let root = [
        "https://login.example/.well-known/oauth-authorization-server",
        "https://login.example/.well-known/openid-configuration",
    ];
    assert_eq!(places(LOGIN), root);
    assert_eq!(places("https://login.example/"), root);
    for text in ["https://login.example/t/1", "https://login.example/t/1/"] {
        assert_eq!(
            places(text),
            [
                "https://login.example/.well-known/oauth-authorization-server/t/1",
                "https://login.example/.well-known/openid-configuration/t/1",
                "https://login.example/t/1/.well-known/openid-configuration",
            ]
        );
    }
}

/// RFC 9728, 3.3. With less, a neighbour on the same host gets a token that is good for all.
#[test]
fn cp22_metadata_of_another_resource_is_used() {
    let place = "/.well-known/oauth-protected-resource/a/mcp";
    let root = "/.well-known/oauth-protected-resource";
    for name in [
        "https://mcp.example/a/mcp",
        // A host has no case, and this is all that is evened out.
        "https://MCP.example/a/mcp",
        "https://mcp.example./a/mcp",
    ] {
        for place in [place, root, "/doc"] {
            assert!(!found(place, name).unwrap().whole_host, "{name}");
        }
    }
    for name in [
        "https://mcp.example:443/a/mcp",
        "https://mcp.example/a/mcp/",
        "https://mcp.example/a",
        "https://mcp.example/a/",
        "https://mcp.example/a/MCP",
        "https://mcp.example/a/%6dcp",
        "https://mcp.example/a/./mcp",
        "https://mcp.example//a/mcp",
        "https://me@mcp.example/a/mcp",
        "https://mcp.example/a/mcp#",
        "https://mcp.example/a/mcp?",
        "https://mcp.example/b/mcp",
        "https://other.example/a/mcp",
        "https://mcp.example.other.example/a/mcp",
        "http://mcp.example/a/mcp",
        "HTTPS://mcp.example/a/mcp",
        " https://mcp.example/a/mcp",
        "",
    ] {
        for place in [place, root] {
            let ours = "https://mcp.example/a/mcp".to_owned();
            let refused = Refused::Resource(name.to_owned(), ours);
            assert_eq!(found(place, name), Err(refused), "{name}");
        }
    }
    // The one exception: the host alone, said at the root of the host.
    for name in ["https://mcp.example", "https://mcp.example/"] {
        assert!(found(root, name).unwrap().whole_host);
        for place in [place, "/doc", "/.well-known/oauth-protected-resource?a"] {
            assert!(matches!(found(place, name), Err(Refused::Resource(..))));
        }
    }
    assert!(found(root, "https://other.example").is_err());
    // The user hears both, and nothing that hides in them.
    let Err(refused) = found(place, "https://mcp.example/\\u202e\\n\\u001b[2J") else {
        panic!("taken");
    };
    let said = refused.to_string();
    assert!(said.contains("https://mcp.example/a/mcp"), "{said}");
    assert!(!said.contains(['\u{202e}', '\n', '\u{1b}']), "{said}");
}

#[test]
fn cp22_login_server_is_chosen_by_somebody_else() {
    let ours = address("https://mcp.example/");
    let place = url("https://mcp.example/.well-known/oauth-protected-resource");
    let read = |servers: &str, client: Option<&Client>| {
        let body = format!(r#"{{"resource":"https://mcp.example","x":1{servers}}}"#);
        let read = resource(&body, &ours, &place, client);
        read.map(|read| read.issuer.as_str().to_owned())
    };
    let two = r#","authorization_servers":["https://a.example","https://b.example/x"]"#;
    assert_eq!(read(two, None), Ok("https://a.example".to_owned()));
    let client = |text| Client {
        issuer: issuer(text),
        id: ClientId::parse("c").unwrap(),
    };
    let written = client("https://b.example/x");
    assert_eq!(
        read(two, Some(&written)),
        Ok("https://b.example/x".to_owned())
    );
    for text in [
        "https://c.example",
        "https://A.example",
        "https://a.example/",
        "https://b.example/x/",
    ] {
        let refused = Refused::OtherServer(text.to_owned());
        assert_eq!(read(two, Some(&client(text))), Err(refused), "{text}");
    }
    for servers in [
        "",
        r#","authorization_servers":[]"#,
        r#","authorization_servers":"https://a.example""#,
        r#","authorization_servers":["http://a.example"]"#,
        r#","authorization_servers":["https://a.example:8443"]"#,
        r#","authorization_servers":["https://10.0.0.1"]"#,
        r#","authorization_servers":["https://localhost"]"#,
        r#","authorization_servers":["https://a.example/?x"]"#,
        r#","authorization_servers":["https://a.example/#x"]"#,
    ] {
        assert_eq!(read(servers, None), Err(Refused::NoServer), "{servers}");
    }
    for body in [
        "",
        "[]",
        "{",
        r#"{"resource":1}"#,
        r#"{"resource":"a","resource":"b"}"#,
    ] {
        let read = resource(body, &ours, &place, None);
        assert!(matches!(read, Err(Refused::Unread(_))), "{body}");
    }
}

#[test]
fn cp22_metadata_of_another_issuer_is_used() {
    let read = |body: &str| server(body, &issuer(LOGIN));
    let honest = read(HONEST).unwrap();
    assert_eq!(honest.token, url("https://login.example/token"));
    assert_eq!(honest.authorization.target(), "/authorize");
    assert!(honest.registration.is_some() && honest.names_itself && honest.offers_offline);
    for name in [
        "https://login.example/",
        "https://LOGIN.example",
        "https://login.example:443",
        "https://other.example",
        "",
    ] {
        let body = HONEST.replacen(LOGIN, name, 1);
        let refused = Refused::Issuer(name.to_owned(), LOGIN.to_owned());
        assert_eq!(read(&body), Err(refused), "{name}");
    }
    for methods in [
        r#""code_challenge_methods_supported":["plain"]"#,
        r#""code_challenge_methods_supported":[]"#,
        r#""code_challenge_methods_supported":"S256""#,
        r#""other":["S256"]"#,
    ] {
        let s256 = r#""code_challenge_methods_supported":["plain","S256"]"#;
        let body = HONEST.replace(s256, methods);
        assert_ne!(body, HONEST);
        assert_eq!(read(&body), Err(Refused::NoS256), "{methods}");
    }
    for name in ["authorize", "token", "register", "revoke"] {
        for other in [
            "http://login.example/x",
            "https://login.example:8443/x",
            "https://127.0.0.1/x",
            "https://[::1]/x",
            "https://localhost/x",
            "https://login.example@evil.example/x",
            "https://login.example/x#y",
            "https://login.example/a b",
            "https://login.example/'",
            "https://login.example/\\n",
            "https://login\\u0435.example/x",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "-a",
        ] {
            let body = HONEST.replace(&format!("{LOGIN}/{name}"), other);
            assert_ne!(body, HONEST);
            assert!(matches!(read(&body), Err(Refused::Address(_))), "{other}");
        }
    }
    // Somebody else who names an honest server, and themselves for the end.
    let theirs = HONEST.replace("login.example/revoke", "evil.example/revoke");
    assert_ne!(theirs, HONEST);
    assert!(honest.revocation.is_some());
    assert_eq!(read(&theirs).unwrap().revocation, None);
    let with = |more: &str| read(&HONEST.replacen('{', &format!("{{{more},"), 1));
    let secret = r#""token_endpoint_auth_methods_supported":["client_secret_basic"]"#;
    assert_eq!(with(secret), Err(Refused::WantsSecret));
    let none = r#""token_endpoint_auth_methods_supported":["client_secret_basic","none"]"#;
    assert!(with(none).is_ok());
    assert!(with(r#""response_types_supported":["token"]"#).is_err());
    assert!(with(r#""response_types_supported":["code"]"#).is_ok());
    for name in ["authorization_endpoint", "token_endpoint", "issuer"] {
        let body = HONEST.replace(name, "nothing");
        assert!(matches!(read(&body), Err(Refused::Unread(_))), "{name}");
    }
    let bare = HONEST
        .replace("registration_endpoint", "a")
        .replace("revocation_endpoint", "b")
        .replace(
            "iss_parameter_supported\":true",
            "iss_parameter_supported\":\"true\"",
        )
        .replace("offline_access", "c");
    let bare = read(&bare).unwrap();
    assert!(bare.registration.is_none() && bare.revocation.is_none());
    assert!(!bare.names_itself && !bare.offers_offline);
}

#[test]
fn cp22_more_is_asked_for_than_the_user_wants() {
    let server = server(HONEST, &issuer(LOGIN)).unwrap();
    let silent = Server {
        offers_offline: false,
        ..server.clone()
    };
    let resource = |scopes: Option<&str>| Resource {
        scopes: scopes.map(scope),
        ..attempt().resource
    };
    let challenged = |words: Option<&str>| Challenge {
        scope: words.map(scope),
        ..Challenge::default()
    };
    let none = Scope::default();
    let ask = |written: Option<&str>, asked, known, before: &Scope| {
        let written = written.map(scope);
        let resource = resource(known);
        wanted(
            written.as_ref(),
            &challenged(asked),
            &resource,
            &silent,
            before,
        )
        .to_string()
    };
    assert_eq!(ask(None, None, None, &none), "");
    assert_eq!(ask(None, None, Some("c b"), &none), "b c");
    assert_eq!(ask(None, Some("a"), Some("b c"), &none), "a");
    assert_eq!(ask(None, Some("a"), Some("b"), &scope("z")), "a z");
    assert_eq!(ask(None, None, None, &scope("z")), "z");
    assert_eq!(ask(Some("read"), Some("a"), Some("b"), &scope("z")), "read");
    let offline = wanted(
        None,
        &challenged(Some("a")),
        &resource(None),
        &server,
        &none,
    );
    assert_eq!(offline.to_string(), "a offline_access");

    assert_eq!(Scope::parse("b  a b").unwrap().to_string(), "a b");
    assert!(Scope::parse("").unwrap().is_empty() && !scope("a").is_empty());
    for text in ["a\"b", "a\\b", "a\nb", "a\tb", "가", "\u{7f}"] {
        assert_eq!(Scope::parse(text), None, "{text}");
    }
    assert!(Scope::parse(&"a".repeat(2048)).is_some());
    assert!(Scope::parse(&"a".repeat(2049)).is_none());
}

#[test]
fn cp22_registration_takes_a_secret() {
    let redirect = "http://127.0.0.1:5/callback";
    let body = registration(redirect, &scope("a b"));
    assert_eq!(
        body,
        r#"{"client_name":"PieCrust","redirect_uris":["http://127.0.0.1:5/callback"],"grant_types":["authorization_code","refresh_token"],"response_types":["code"],"token_endpoint_auth_method":"none","application_type":"native","scope":"a b"}"#
    );
    assert!(!registration(redirect, &Scope::default()).contains("scope"));
    let id = |body: &str| registered(body).map(|id| id.as_str().to_owned());
    assert_eq!(id(r#"{"client_id":"abc"}"#), Ok("abc".to_owned()));
    let public = r#"{"client_id":"abc","token_endpoint_auth_method":"none","client_secret":""}"#;
    assert_eq!(id(public), Ok("abc".to_owned()));
    for body in [
        r#"{"client_id":"abc","client_secret":"s"}"#,
        r#"{"client_id":"abc","token_endpoint_auth_method":"client_secret_post"}"#,
    ] {
        assert_eq!(id(body), Err(Refused::WantsSecret));
    }
    for body in [
        "{}",
        "[]",
        r#"{"client_id":1}"#,
        r#"{"client_id":""}"#,
        r#"{"client_id":"a\nb"}"#,
        &format!(r#"{{"client_id":"{}"}}"#, "a".repeat(1025)),
    ] {
        assert!(matches!(id(body), Err(Refused::Unread(_))), "{body}");
    }
}

#[test]
fn cp22_page_says_something_else_than_what_was_checked() {
    let mut attempt = attempt();
    let said = "response_type=code&client_id=client%261&redirect_uri=http%3A%2F%2F127.0.0.1%3A5%2F\
                callback&state=S&code_challenge=C&code_challenge_method=S256&resource=https%3A%2F%2F\
                mcp.example%2Fa%2Fmcp&scope=read%20write";
    let page = attempt.page("S", "C");
    assert_eq!(
        page,
        Some(format!("https://login.example/authorize?{said}"))
    );
    let body = attempt.redeem("c+/=&", "V");
    assert_eq!(
        body,
        "grant_type=authorization_code&code=c%2B%2F%3D%26&redirect_uri=http%3A%2F%2F127.0.0.1%3A5%2F\
         callback&client_id=client%261&code_verifier=V&resource=https%3A%2F%2Fmcp.example%2Fa%2Fmcp"
    );
    attempt.server.authorization = url("https://login.example/authorize?tenant=7");
    let page = attempt.page("S", "C");
    let expected = format!("https://login.example/authorize?tenant=7&{said}");
    assert_eq!(page, Some(expected));
    for query in [
        "client_id=evil",
        "a=b&redirect%5Furi=x",
        "state",
        "%",
        "scope=all",
        "response_type=token",
        "request=e30.e30.",
        "tenant=7&request_uri=https://evil.example/r",
        "Request_URI=x",
        "response_mode=fragment",
        "prompt=none",
        "claims=x",
        "resource=x",
        "client_secret=x",
        "kdc_dh_creds=x",
    ] {
        attempt.server.authorization = url(&format!("https://login.example/authorize?{query}"));
        assert_eq!(attempt.page("S", "C"), None, "{query}");
    }
    attempt.server.authorization = url(LOGIN);
    attempt.scope = Scope::default();
    let page = attempt.page("S", "C").unwrap();
    assert!(page.starts_with("https://login.example/?"), "{page}");
    assert!(!page.contains("scope"), "{page}");
}

#[test]
fn cp22_answer_of_another_login_server_is_taken() {
    let mut attempt = attempt();
    let read = |attempt: &Attempt, query: &str| match attempt.answer(query, |state| state == "S-1")
    {
        Answer::NotOurs => "not ours".to_owned(),
        Answer::Code(code) => format!("code {code}"),
        Answer::Error(code) => format!("error {code:?}"),
    };
    let iss = "iss=https%3A%2F%2Flogin.example";
    let query = format!("code=c%2B1&state=S-1&{iss}&other=%41");
    assert_eq!(read(&attempt, &query), "code c+1");
    let denied = format!("error=access_denied&error_description=%1b&state=S-1&{iss}");
    assert_eq!(read(&attempt, &denied), r#"error Some("access_denied")"#);
    let strange = format!("error=Call+me&state=S-1&{iss}");
    assert_eq!(read(&attempt, &strange), "error None");
    for query in [
        String::new(),
        "code=c&state=S-1".to_owned(),
        format!("code=c&{iss}"),
        format!("code=c&state=S-2&{iss}"),
        format!("code=c&state=S-1&state=S-2&{iss}"),
        format!("code=c&code=d&state=S-1&{iss}"),
        format!("code=c&state=S-1&{iss}&{iss}"),
        format!("code=&state=S-1&{iss}"),
        format!("code=a%0ab&state=S-1&{iss}"),
        format!("code=c&error=x&state=S-1&{iss}"),
        format!("state=S-1&{iss}"),
        format!("code=%ff&state=S-1&{iss}"),
        format!("code=%4&state=S-1&{iss}"),
        format!("code={}&state=S-1&{iss}", "c".repeat(4097)),
        "code=c&state=S-1&iss=https%3A%2F%2Flogin.example%2F".to_owned(),
        "code=c&state=S-1&iss=https%3A%2F%2FLOGIN.example".to_owned(),
        "code=c&state=S-1&iss=https%3A%2F%2Fevil.example".to_owned(),
        "error=access_denied&state=S-1&iss=https%3A%2F%2Fevil.example".to_owned(),
        "error=access_denied&state=S-1".to_owned(),
    ] {
        assert_eq!(read(&attempt, &query), "not ours", "{query}");
    }
    // One that does not promise its name may leave it out, and may not lie about it.
    attempt.server.names_itself = false;
    assert_eq!(read(&attempt, "code=c&state=S-1"), "code c");
    let lie = "code=c&state=S-1&iss=https%3A%2F%2Fevil.example";
    assert_eq!(read(&attempt, lie), "not ours");
}

#[test]
fn cp22_token_that_cannot_be_used_is_kept() {
    let fits = |body: &str| granted(body).is_ok();
    let with = |more: &str| format!(r#"{{"access_token":"a","token_type":"Bearer"{more}}}"#);
    assert!(fits(&with("")));
    assert!(fits(&with(r#","refresh_token":null,"expires_in":null"#)));
    let long = |length| {
        format!(
            r#"{{"access_token":"{}","token_type":"bearer"}}"#,
            "a".repeat(length)
        )
    };
    assert!(fits(&long(4096)));
    for body in [
        "",
        "[]",
        r#"{"token_type":"Bearer"}"#,
        r#"{"access_token":"a"}"#,
        r#"{"access_token":"a","token_type":"DPoP"}"#,
        r#"{"access_token":"","token_type":"Bearer"}"#,
        r#"{"access_token":"a\r\nx: y","token_type":"Bearer"}"#,
        r#"{"access_token":1,"token_type":"Bearer"}"#,
        &with(r#","refresh_token":"a b""#),
        &with(r#","refresh_token":7"#),
        &long(4097),
    ] {
        assert!(!fits(body), "{body}");
    }
    let code = |body: &str| error_code(body);
    let said = r#"{"error":"invalid_grant","error_description":"token R-1 is bad"}"#;
    assert_eq!(code(said).as_deref(), Some(super::INVALID_GRANT));
    for body in [
        "",
        "{}",
        r#"{"error":{"code":"x"}}"#,
        r#"{"error":"R-1 is bad"}"#,
        r#"{"error":""}"#,
        &format!(r#"{{"error":"{}"}}"#, "a".repeat(65)),
    ] {
        assert_eq!(code(body), None, "{body}");
    }
}

#[test]
fn cp22_kept_sign_in_is_read_as_another() {
    let ours = address("https://mcp.example/a/mcp");
    let kept = entry();
    let text = kept.write().unwrap();
    assert_eq!(
        text,
        r#"{"version":1,"issuer":"https://login.example","token_endpoint":"https://login.example/token","revocation_endpoint":"https://login.example/revoke","client_id":"client&1","resource":"https://mcp.example/a/mcp","scope":"read write","access":"A-1","refresh":"R-1","expires":4600}"#
    );
    assert!(Entry::read(&text, &ours) == Some(kept.clone()));
    // A token is for the address that it was made for.
    for other in ["https://mcp.example/b", "https://other.example/a/mcp"] {
        assert!(Entry::read(&text, &address(other)).is_none(), "{other}");
    }
    let host = text.replace("mcp.example/a/mcp", "mcp.example");
    assert!(Entry::read(&host, &ours).is_some());
    for (from, to) in [
        ("\"version\":1", "\"version\":2"),
        ("\"version\":1", "\"version\":\"1\""),
        ("https://login.example/token", "http://login.example/token"),
        ("https://login.example/revoke", "https://10.0.0.1/revoke"),
        ("\"https://login.example/revoke\"", "1"),
        ("https://mcp.example/a/mcp", "https://mcp.example/a"),
        ("A-1", "A\\n1"),
        ("R-1", ""),
        ("4600", "-1"),
        (",\"expires\":4600", ""),
        ("client&1", ""),
        ("}", ""),
    ] {
        let changed = text.replace(from, to);
        assert_ne!(changed, text);
        assert!(Entry::read(&changed, &ours).is_none(), "{changed}");
    }
    let bare = tokens(r#"{"access_token":"A","token_type":"bearer","scope":"read"}"#);
    let bare = Entry::new(&attempt(), bare, 0);
    assert_eq!(bare.scope, scope("read"));
    assert!(!bare.ends_before(u64::MAX) && bare.refresh().is_none());
    assert!(Entry::read(&bare.write().unwrap(), &ours) == Some(bare));

    let long = Entry {
        scope: Scope::up_to(&"s".repeat(MAX_ENTRY), MAX_ENTRY).unwrap(),
        ..kept.clone()
    };
    assert!(long.write().is_none());
    let spaces = format!("{text}{}", " ".repeat(MAX_ENTRY));
    assert!(Entry::read(&spaces, &ours).is_none());
}

#[test]
fn cp22_old_token_comes_back_after_a_refresh() {
    let kept = entry();
    assert!(kept.ends_before(4601) && !kept.ends_before(4600));
    assert_eq!(
        kept.refresh().unwrap(),
        "grant_type=refresh_token&refresh_token=R-1&client_id=client%261&resource=https%3A%2F%2F\
         mcp.example%2Fa%2Fmcp"
    );
    assert_eq!(
        kept.revocations(),
        [
            "token=R-1&token_type_hint=refresh_token&client_id=client%261",
            "token=A-1&token_type_hint=access_token&client_id=client%261",
        ]
    );
    let new =
        r#"{"access_token":"A-2","token_type":"bearer","refresh_token":"R-2","expires_in":9}"#;
    let renewed = kept.renewed(tokens(new), 5000);
    let refresh = renewed.refresh().unwrap();
    assert_eq!(renewed.access(), "A-2");
    assert!(refresh.contains("R-2") && !refresh.contains("R-1"));
    assert!(renewed.ends_before(5010) && !renewed.ends_before(5009));
    assert_eq!(renewed.scope, kept.scope);
    assert!(renewed.token == kept.token && renewed.issuer == kept.issuer);
    // RFC 6749, 6: without a new one, the old one still counts.
    let silent = tokens(r#"{"access_token":"A-3","token_type":"bearer","scope":"read"}"#);
    let silent = kept.renewed(silent, 5000);
    assert!(silent.refresh().unwrap().contains("R-1"));
    assert_eq!(silent.scope, scope("read"));
    assert!(!silent.ends_before(u64::MAX));
}
