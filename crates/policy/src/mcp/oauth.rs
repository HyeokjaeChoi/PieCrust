//! Sign-in at a remote MCP server (ADR 0014): what a server and a login server say, read, and what
//! goes to them, written.
//!
//! Whatever is read here comes from somebody who may lie. Nothing in here opens, sends or keeps
//! anything. What holds a secret has no `Debug`, so nothing can print it.

use std::collections::BTreeSet;
use std::fmt;

use super::Address;
use super::message::reason;
use crate::domain::Host;
use crate::llm::{Json, parse, quote};

/// Most bytes of an answer that are read during a sign-in.
pub const MAX_ANSWER: usize = 65_536;
/// Longest entry in the credential store.
pub const MAX_ENTRY: usize = 16 << 10;
/// Longest header with a challenge.
const MAX_CHALLENGE: usize = 8 << 10;
const MAX_URL: usize = 2 << 10;
const MAX_SCOPE: usize = 2 << 10;
const MAX_CLIENT: usize = 1 << 10;
/// Longest access token, refresh token and code. The token goes into one header.
const MAX_TOKEN: usize = 4 << 10;
const MAX_CODE: usize = 64;

const OF_RESOURCE: &str = "/.well-known/oauth-protected-resource";
const OF_SERVER: &str = "/.well-known/oauth-authorization-server";
const OF_OPENID: &str = "/.well-known/openid-configuration";

/// The error with which a login server says that a refresh token counts no more.
pub const INVALID_GRANT: &str = "invalid_grant";

/// What `mcp.toml` says of the sign-in at a server.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OAuth {
    /// `None` to register anew at each sign-in.
    pub client: Option<Client>,
    /// `None` to ask for what the server wants.
    pub scope: Option<Scope>,
}

/// PieCrust as the user has registered it by hand. It is no secret, and it belongs to the one
/// login server that gave it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Client {
    pub issuer: Issuer,
    pub id: ClientId,
}

/// Visible ASCII, so it needs no cleaning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientId(String);

impl ClientId {
    pub fn parse(text: &str) -> Option<Self> {
        is_visible(text, MAX_CLIENT).then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Permissions, each once. Made of visible ASCII, so it needs no cleaning.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scope(BTreeSet<String>);

impl Scope {
    pub fn parse(text: &str) -> Option<Self> {
        Self::up_to(text, MAX_SCOPE)
    }

    fn up_to(text: &str, limit: usize) -> Option<Self> {
        // RFC 6749, 3.3.
        let named = |name: &str| {
            let fits = |byte: u8| byte.is_ascii_graphic() && !b"\"\\".contains(&byte);
            name.bytes().all(fits)
        };
        let names = text.split(' ').filter(|name| !name.is_empty());
        let fits = text.len() <= limit && names.clone().all(named);
        fits.then(|| Self(names.map(str::to_owned).collect()))
    }

    /// All of both.
    #[must_use]
    pub fn with(&self, other: &Self) -> Self {
        Self(self.0.union(&other.0).cloned().collect())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Display for Scope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (at, name) in self.0.iter().enumerate() {
            if at > 0 {
                f.write_str(" ")?;
            }
            f.write_str(name)?;
        }
        Ok(())
    }
}

/// An address that a server names: `https`, port 443, a host name, and what follows it. Visible
/// ASCII without a character that a shell or a header could take for something else than text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Url {
    host: Host,
    target: String,
}

impl Url {
    pub fn parse(text: &str) -> Option<Self> {
        let rest = text.strip_prefix("https://")?;
        let (host, target) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
        let plain = |byte: u8| byte.is_ascii_graphic() && !b"\"#<>\\^`{|}'".contains(&byte);
        if text.len() > MAX_URL || !target.bytes().all(plain) {
            return None;
        }
        let slash = if target.starts_with('/') { "" } else { "/" };
        Some(Self {
            host: Host::parse(host).ok()?,
            target: format!("{slash}{target}"),
        })
    }

    fn at(host: &Host, target: String) -> Self {
        Self {
            host: host.clone(),
            target,
        }
    }

    pub fn host(&self) -> &Host {
        &self.host
    }

    /// The path with the query. Begins with `/`.
    pub fn target(&self) -> &str {
        &self.target
    }

    fn query(&self) -> Option<&str> {
        self.target.split_once('?').map(|(_, query)| query)
    }
}

impl fmt::Display for Url {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "https://{}{}", self.host, self.target)
    }
}

/// The name of a login server, which is also its address. Compared as it was written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issuer {
    written: String,
    url: Url,
}

impl Issuer {
    pub fn parse(text: &str) -> Option<Self> {
        let url = Url::parse(text).filter(|url| url.query().is_none())?;
        Some(Self {
            written: text.to_owned(),
            url,
        })
    }

    pub fn as_str(&self) -> &str {
        &self.written
    }
}

/// Why there is no sign-in. The texts are for the user, and safe to draw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// What this names is not understood.
    Unread(&'static str),
    /// What the server announces as itself, and what it should have.
    Resource(String, String),
    /// The server names no login server, or none with an address that PieCrust would call.
    NoServer,
    /// Another one than the user has written beside `client_id`: the one written.
    OtherServer(String),
    /// What the login server calls itself, and what it should have.
    Issuer(String, String),
    /// An address that is not `https` on port 443.
    Address(&'static str),
    /// It does not say that it checks the code verifier.
    NoS256,
    /// It takes no program without a secret of its own.
    WantsSecret,
    /// It registers no program, and the user has written no `client_id`.
    NoRegistration,
    /// It sent a token that PieCrust cannot use.
    Token,
}

const OF_THE_MCP_SERVER: &str = "MCP 서버의 로그인 안내";
const OF_THE_LOGIN_SERVER: &str = "로그인 서버의 안내";

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unread(what) => write!(f, "{what}를 이해하지 못했습니다"),
            Self::Resource(announced, expected) => write!(
                f,
                "서버가 알린 자기 주소가 적은 주소와 다릅니다. 서버가 알린 것: {announced} · 적은 \
                 것: {expected}. 적은 주소가 맞으면 서버를 만든 곳에 이 두 주소를 알리세요"
            ),
            Self::NoServer => f.write_str("서버가 쓸 수 있는 로그인 서버를 알리지 않았습니다"),
            Self::OtherServer(written) => write!(
                f,
                "서버가 알린 로그인 서버 가운데 mcp.toml의 issuer와 같은 것이 없습니다: {written}"
            ),
            Self::Issuer(announced, expected) => write!(
                f,
                "로그인 서버가 다른 이름을 댔습니다. 댄 이름: {announced} · 기다린 이름: {expected}"
            ),
            Self::Address(what) => write!(f, "{what}가 https와 443번 port의 주소가 아닙니다"),
            Self::NoS256 => f.write_str(
                "로그인 서버가 PKCE S256을 알리지 않습니다. 이것 없이는 로그인하지 않습니다",
            ),
            Self::WantsSecret => {
                f.write_str("비밀이 있는 프로그램만 받습니다. 이 서버는 아직 지원하지 않습니다")
            }
            Self::NoRegistration => f.write_str(
                "로그인 서버가 프로그램 등록을 받지 않습니다. 그 서비스에서 client_id를 만들어 \
                 mcp.toml에 issuer와 함께 적으세요. 돌아올 주소는 http://127.0.0.1/callback입니다",
            ),
            Self::Token => f.write_str("로그인 서버가 쓸 수 없는 token을 주었습니다"),
        }
    }
}

fn is_visible(text: &str, most: usize) -> bool {
    (1..=most).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_graphic())
}

fn text<'a>(json: &'a Json<'_>, name: &str) -> Option<&'a str> {
    match json.member(name) {
        Some(Json::Text(text)) => Some(text),
        Some(_) | None => None,
    }
}

/// The texts of a list, `None` if there is no list. What is no text is left out.
fn texts<'a>(json: &'a Json<'_>, name: &str) -> Option<Vec<&'a str>> {
    let Some(Json::List(items)) = json.member(name) else {
        return None;
    };
    let each = items.iter().filter_map(|item| match item {
        Json::Text(text) => Some(text.as_str()),
        Json::Null | Json::Bool(_) | Json::Number(_) | Json::List(_) | Json::Object(_) => None,
    });
    Some(each.collect())
}

fn object(body: &str) -> Option<Json<'_>> {
    parse(body)
        .ok()
        .filter(|json| matches!(json, Json::Object(_)))
}

// ---------------------------------------------------------------------------------------
// What the MCP server says
// ---------------------------------------------------------------------------------------

/// What a server says with 401 or 403.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Challenge {
    /// Where its document is, as written.
    metadata: Option<String>,
    pub scope: Option<Scope>,
    /// The token is good, and does not reach far enough.
    pub wants_more: bool,
}

/// Reads the first challenge for a bearer token in these values of `WWW-Authenticate`. Without
/// one that is understood it is as if the server had said nothing.
pub fn challenge<'a>(values: impl IntoIterator<Item = &'a str>) -> Challenge {
    let mut found = values.into_iter().map(bearer);
    found.find_map(|found| found).unwrap_or_default()
}

/// RFC 9110, 11.6.1: schemes and their parameters in one list with commas.
fn bearer(value: &str) -> Option<Challenge> {
    let mut rest = value;
    if value.len() > MAX_CHALLENGE {
        return None;
    }
    let mut ours: Option<Vec<(String, String)>> = None;
    loop {
        rest = rest.trim_start_matches([' ', '\t', ',']);
        if rest.is_empty() {
            break;
        }
        let is_name = |c: char| c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~/".contains(c);
        let (name, after) = rest.split_at(rest.find(|c| !is_name(c)).unwrap_or(rest.len()));
        if name.is_empty() {
            return None;
        }
        let Some(value) = after.trim_start_matches([' ', '\t']).strip_prefix('=') else {
            // A scheme. The one before it ends here.
            if ours.is_some() {
                break;
            }
            ours = name.eq_ignore_ascii_case("bearer").then(Vec::new);
            rest = after;
            continue;
        };
        let value = value.trim_start_matches([' ', '\t']);
        let (value, after) = match value.strip_prefix('"') {
            Some(quoted) => unquote(quoted)?,
            // The end of what is no parameter, as `dGVzdA==`, is stepped over here too.
            None => {
                let (value, after) =
                    value.split_at(value.find([' ', '\t', ',']).unwrap_or(value.len()));
                (value.to_owned(), after)
            }
        };
        rest = after;
        if let Some(ours) = &mut ours {
            let name = name.to_ascii_lowercase();
            // Two answers to one question: neither counts.
            if ours.iter().any(|(known, _)| *known == name) {
                return None;
            }
            ours.push((name, value));
        }
    }
    let ours = ours?;
    let of = |name: &str| {
        let found = ours.iter().find(|(known, _)| known == name);
        found.map(|(_, value)| value.as_str())
    };
    Some(Challenge {
        metadata: of("resource_metadata").map(str::to_owned),
        scope: of("scope").and_then(Scope::parse),
        wants_more: of("error") == Some("insufficient_scope"),
    })
}

/// What stands before the closing quote, and what follows it.
fn unquote(text: &str) -> Option<(String, &str)> {
    let (mut value, mut escaped) = (String::new(), false);
    for (at, c) in text.char_indices() {
        match c {
            _ if escaped => {
                value.push(c);
                escaped = false;
            }
            '\\' => escaped = true,
            '"' => return Some((value, text.get(at + 1..)?)),
            _ => value.push(c),
        }
    }
    None
}

/// Where the document of the server at `address` may be, in the order to look. A place that the
/// server names on another host is not one of them.
pub fn resource_places(address: &Address, challenge: &Challenge) -> Vec<Url> {
    let host = address.host();
    let named = challenge.metadata.as_deref().and_then(Url::parse);
    let mut places: Vec<Url> = named
        .into_iter()
        .filter(|named| named.host() == host)
        .collect();
    let path = match address.path() {
        "/" => "",
        path => path,
    };
    for target in [format!("{OF_RESOURCE}{path}"), OF_RESOURCE.to_owned()] {
        let place = Url::at(host, target);
        if !places.contains(&place) {
            places.push(place);
        }
    }
    places
}

/// What a server says of itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resource {
    /// For whom the token is made, as the server wrote it.
    name: String,
    /// The server speaks for its whole host, so the token is good for all of it.
    pub whole_host: bool,
    pub issuer: Issuer,
    scopes: Option<Scope>,
}

/// Reads the document that was found at `place`. RFC 9728, 3.3: it must name exactly the address
/// that it was asked for, which for the place at the root is the host alone.
///
/// Both addresses are compared after [`Address::parse`] has read them. That writes a host in small
/// letters and an empty path as `/`, and takes no port, no percent sign, no user name, no query
/// and no fragment. Nothing else is evened out.
pub fn resource(
    body: &str,
    address: &Address,
    place: &Url,
    client: Option<&Client>,
) -> Result<Resource, Refused> {
    let unread = Refused::Unread(OF_THE_MCP_SERVER);
    let json = object(body).ok_or_else(|| unread.clone())?;
    let name = text(&json, "resource").ok_or(unread)?;
    let named = Address::parse(name);
    let is_ours = named.as_ref() == Some(address);
    let is_host = named.is_some_and(|named| named.host() == address.host() && named.path() == "/");
    if !is_ours && !(is_host && place.target() == OF_RESOURCE) {
        return Err(Refused::Resource(reason(name), address.to_string()));
    }
    let servers = texts(&json, "authorization_servers").unwrap_or_default();
    let issuer = match client {
        Some(client) => {
            let written = client.issuer.as_str();
            let listed = servers.contains(&written);
            let other = || Refused::OtherServer(written.to_owned());
            listed.then(|| client.issuer.clone()).ok_or_else(other)?
        }
        None => {
            let first = servers.first();
            let first = first.and_then(|first| Issuer::parse(first));
            first.ok_or(Refused::NoServer)?
        }
    };
    let scopes = texts(&json, "scopes_supported").map(|scopes| scopes.join(" "));
    Ok(Resource {
        name: name.to_owned(),
        whole_host: !is_ours,
        issuer,
        scopes: scopes.and_then(|scopes| Scope::parse(&scopes)),
    })
}

// ---------------------------------------------------------------------------------------
// What the login server says
// ---------------------------------------------------------------------------------------

/// Where the document of a login server may be, in the order of the specification.
pub fn server_places(issuer: &Issuer) -> Vec<Url> {
    let path = issuer.url.target().trim_end_matches('/');
    let mut targets = vec![format!("{OF_SERVER}{path}"), format!("{OF_OPENID}{path}")];
    if !path.is_empty() {
        targets.push(format!("{path}{OF_OPENID}"));
    }
    let places = targets.into_iter();
    places
        .map(|target| Url::at(&issuer.url.host, target))
        .collect()
}

/// A login server that can be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    pub issuer: Issuer,
    /// Where the user signs in.
    pub authorization: Url,
    /// Where the code goes, and later the refresh token.
    pub token: Url,
    pub registration: Option<Url>,
    revocation: Option<Url>,
    /// It has said that each answer names the login server.
    names_itself: bool,
    offers_offline: bool,
}

/// Reads the document of the login server that is called `issuer`. RFC 8414, 3.3.
pub fn server(body: &str, issuer: &Issuer) -> Result<Server, Refused> {
    let unread = || Refused::Unread(OF_THE_LOGIN_SERVER);
    let json = object(body).ok_or_else(unread)?;
    let name = text(&json, "issuer").ok_or_else(unread)?;
    if name != issuer.as_str() {
        let expected = issuer.as_str().to_owned();
        return Err(Refused::Issuer(reason(name), expected));
    }
    let maybe = |name: &str, what: &'static str| match json.member(name) {
        None | Some(Json::Null) => Ok(None),
        Some(_) => {
            let url = text(&json, name).and_then(Url::parse);
            url.map(Some).ok_or(Refused::Address(what))
        }
    };
    let needed = |name, what| maybe(name, what)?.ok_or_else(unread);
    let has = |name: &str, wanted: &str| texts(&json, name).map(|all| all.contains(&wanted));
    if has("code_challenge_methods_supported", "S256") != Some(true) {
        return Err(Refused::NoS256);
    }
    // Not every server that takes them says so, and then the registration tells.
    if has("token_endpoint_auth_methods_supported", "none") == Some(false) {
        return Err(Refused::WantsSecret);
    }
    if has("response_types_supported", "code") == Some(false) {
        return Err(unread());
    }
    let says = json.member("authorization_response_iss_parameter_supported");
    let token = needed("token_endpoint", "token을 주는 곳")?;
    // The refresh token goes there too. It is for the host that gave it, whoever names another.
    let revocation = maybe("revocation_endpoint", "token을 끊는 곳")?;
    let revocation = revocation.filter(|at| at.host() == token.host());
    Ok(Server {
        issuer: issuer.clone(),
        authorization: needed("authorization_endpoint", "로그인하는 곳")?,
        token,
        registration: maybe("registration_endpoint", "프로그램을 등록하는 곳")?,
        revocation,
        names_itself: matches!(says, Some(Json::Bool(true))),
        offers_offline: has("scopes_supported", OFFLINE) == Some(true),
    })
}

const OFFLINE: &str = "offline_access";

/// What to ask for: what the user has written, and otherwise what the server said last, or what it
/// knows, with all that was granted or missed `before`. A login server that gives refresh tokens
/// only on demand is asked for one in any case.
pub fn wanted(
    written: Option<&Scope>,
    challenge: &Challenge,
    resource: &Resource,
    server: &Server,
    before: &Scope,
) -> Scope {
    let mut wanted = written.cloned().unwrap_or_else(|| {
        let asked = challenge.scope.as_ref().or(resource.scopes.as_ref());
        asked.map_or_else(|| before.clone(), |asked| asked.with(before))
    });
    if server.offers_offline {
        wanted.0.insert(OFFLINE.to_owned());
    }
    wanted
}

/// The body that registers PieCrust. RFC 7591, 2.
pub fn registration(redirect: &str, scope: &Scope) -> String {
    let mut body = r#"{"client_name":"PieCrust","redirect_uris":["#.to_owned();
    quote(redirect, &mut body);
    body.push_str(
        r#"],"grant_types":["authorization_code","refresh_token"],"response_types":["code"],"token_endpoint_auth_method":"none","application_type":"native""#,
    );
    if !scope.is_empty() {
        body.push_str(r#","scope":"#);
        quote(&scope.to_string(), &mut body);
    }
    body.push('}');
    body
}

/// Reads the answer to a registration.
pub fn registered(body: &str) -> Result<ClientId, Refused> {
    let unread = || Refused::Unread("프로그램 등록의 답");
    let json = object(body).ok_or_else(unread)?;
    let has_secret = match text(&json, "token_endpoint_auth_method") {
        Some(method) => method != "none",
        None => json.member("client_secret").is_some(),
    };
    if has_secret {
        return Err(Refused::WantsSecret);
    }
    let id = text(&json, "client_id");
    id.and_then(ClientId::parse).ok_or_else(unread)
}

// ---------------------------------------------------------------------------------------
// The way through the browser
// ---------------------------------------------------------------------------------------

/// What both requests of one sign-in say alike.
pub struct Attempt {
    pub server: Server,
    pub resource: Resource,
    pub client: ClientId,
    /// Where the browser comes back to.
    pub redirect: String,
    pub scope: Scope,
}

/// Every name in IANA's list of OAuth parameters, as of 2026-12-26. Some of them have a login
/// server read the whole request somewhere else, as `request_uri` does.
const REGISTERED: &str = "\
    client_id client_secret response_type redirect_uri scope state code error \
    error_description error_uri grant_type access_token token_type expires_in username \
    password refresh_token nonce display prompt max_age ui_locales claims_locales \
    id_token_hint login_hint acr_values claims registration request request_uri id_token \
    session_state assertion client_assertion client_assertion_type code_verifier \
    code_challenge code_challenge_method claim_token pct rpt ticket upgraded vtr device_code \
    resource audience requested_token_type subject_token subject_token_type actor_token \
    actor_token_type issued_token_type response_mode nfv_token iss sub aud exp nbf iat jti \
    ace_profile nonce1 nonce2 ace_client_recipientid ace_server_recipientid req_cnf rs_cnf \
    cnf authorization_details dpop_jkt sign_info kdcchallenge trust_chain dcql_query \
    client_metadata request_uri_method transaction_data wallet_nonce response_uri vp_token \
    verifier_info expected_origins ecdh_info kdc_dh_creds";

impl Attempt {
    /// The address for the user's browser. `None` if the login server has put a word into its own
    /// address that OAuth gives a meaning: then it may do something else than what the user was
    /// shown.
    pub fn page(&self, state: &str, challenge: &str) -> Option<String> {
        let scope = self.scope.to_string();
        let mut pairs = vec![
            ("response_type", "code"),
            ("client_id", self.client.as_str()),
            ("redirect_uri", &self.redirect),
            ("state", state),
            ("code_challenge", challenge),
            ("code_challenge_method", "S256"),
            ("resource", &self.resource.name),
        ];
        if !scope.is_empty() {
            pairs.push(("scope", &scope));
        }
        let at = &self.server.authorization;
        let own = at.query().unwrap_or_default();
        let own = own.split('&').map(|pair| pair.split('=').next());
        for name in own.flatten() {
            let name = decode(name)?;
            if REGISTERED
                .split(' ')
                .any(|known| known.eq_ignore_ascii_case(&name))
            {
                return None;
            }
        }
        let mark = if at.query().is_some() { '&' } else { '?' };
        Some(format!("{at}{mark}{}", form(&pairs)))
    }

    /// The body that gives a code for a token.
    pub fn redeem(&self, code: &str, verifier: &str) -> String {
        form(&[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", &self.redirect),
            ("client_id", self.client.as_str()),
            ("code_verifier", verifier),
            ("resource", &self.resource.name),
        ])
    }

    /// Reads what the browser came back with. `is_state` says whether a text is the state of this
    /// sign-in.
    pub fn answer(&self, query: &str, is_state: impl Fn(&str) -> bool) -> Answer {
        let (mut code, mut state, mut issuer, mut error) = (None, None, None, None);
        for pair in query.split('&') {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            let place = match decode(name).as_deref() {
                Some("code") => &mut code,
                Some("state") => &mut state,
                Some("iss") => &mut issuer,
                Some("error") => &mut error,
                Some(_) => continue,
                None => return Answer::NotOurs,
            };
            let Some(value) = decode(value).filter(|_| place.is_none()) else {
                return Answer::NotOurs;
            };
            *place = Some(value);
        }
        // Before anything else is looked at: whoever does not know it says nothing to us.
        if !state.as_deref().is_some_and(is_state) {
            return Answer::NotOurs;
        }
        // RFC 9207, 2.4: compared as text.
        let is_server = match &issuer {
            Some(issuer) => issuer == self.server.issuer.as_str(),
            None => !self.server.names_itself,
        };
        match (is_server, code, error) {
            (true, Some(code), None) if is_visible(&code, MAX_TOKEN) => Answer::Code(code),
            (true, None, Some(error)) => Answer::Error(plain_code(&error)),
            _ => Answer::NotOurs,
        }
    }
}

/// What came back from the browser.
pub enum Answer {
    /// Of somebody else, or nothing that means anything. The wait goes on.
    NotOurs,
    Code(String),
    /// The login server says no. Its code, if it is one, and none of its words.
    Error(Option<String>),
}

fn plain_code(code: &str) -> Option<String> {
    let plain = |byte: u8| byte.is_ascii_lowercase() || byte == b'_';
    let fits = (1..=MAX_CODE).contains(&code.len()) && code.bytes().all(plain);
    fits.then(|| code.to_owned())
}

/// `application/x-www-form-urlencoded`, with everything escaped that could be read as something
/// else.
fn form(pairs: &[(&str, &str)]) -> String {
    let mut out = String::new();
    for (name, value) in pairs {
        if !out.is_empty() {
            out.push('&');
        }
        out.push_str(name);
        out.push('=');
        for byte in value.bytes() {
            if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                out.push(char::from(byte));
            } else {
                out.push_str(&format!("%{byte:02X}"));
            }
        }
    }
    out
}

fn decode(text: &str) -> Option<String> {
    let mut bytes = text.bytes();
    let mut out = Vec::new();
    while let Some(byte) = bytes.next() {
        out.push(match byte {
            b'+' => b' ',
            b'%' => {
                let mut digit = || char::from(bytes.next()?).to_digit(16);
                u8::try_from(digit()? * 16 + digit()?).ok()?
            }
            other => other,
        });
    }
    String::from_utf8(out).ok()
}

// ---------------------------------------------------------------------------------------
// Tokens
// ---------------------------------------------------------------------------------------

/// What a login server gave.
pub struct Granted {
    access: String,
    refresh: Option<String>,
    /// In seconds.
    lifetime: Option<u64>,
    scope: Option<Scope>,
}

/// Reads a good answer of the token endpoint.
pub fn granted(body: &str) -> Result<Granted, Refused> {
    let json = object(body).ok_or(Refused::Token)?;
    let token = |name| match json.member(name) {
        None | Some(Json::Null) => Ok(None),
        Some(Json::Text(token)) if is_visible(token, MAX_TOKEN) => Ok(Some(token.clone())),
        Some(_) => Err(Refused::Token),
    };
    let bearer = text(&json, "token_type").is_some_and(|kind| kind.eq_ignore_ascii_case("bearer"));
    let access = token("access_token")?.filter(|_| bearer);
    Ok(Granted {
        access: access.ok_or(Refused::Token)?,
        refresh: token("refresh_token")?,
        lifetime: json.member("expires_in").and_then(Json::count),
        scope: text(&json, "scope").and_then(Scope::parse),
    })
}

/// The code of an error that a login server answers, and none of its words.
pub fn error_code(body: &str) -> Option<String> {
    plain_code(text(&object(body)?, "error")?)
}

/// A sign-in as it is kept in the credential store. It holds where its refresh token goes, so that
/// no later word of a server changes that.
#[derive(Clone, PartialEq, Eq)]
pub struct Entry {
    pub issuer: Issuer,
    pub token: Url,
    pub revocation: Option<Url>,
    client: ClientId,
    resource: String,
    pub scope: Scope,
    access: String,
    /// In seconds since 1970. `None` if the login server did not say.
    expires: Option<u64>,
    refresh: Option<String>,
}

impl Entry {
    /// `now` is in seconds since 1970.
    pub fn new(attempt: &Attempt, granted: Granted, now: u64) -> Self {
        Self {
            issuer: attempt.server.issuer.clone(),
            token: attempt.server.token.clone(),
            revocation: attempt.server.revocation.clone(),
            client: attempt.client.clone(),
            resource: attempt.resource.name.clone(),
            // RFC 6749, 5.1: it says so if it is another one.
            scope: granted.scope.unwrap_or_else(|| attempt.scope.clone()),
            access: granted.access,
            expires: granted
                .lifetime
                .map(|lifetime| now.saturating_add(lifetime)),
            refresh: granted.refresh,
        }
    }

    /// After a refresh. A login server that gives no new refresh token leaves the old one.
    #[must_use]
    pub fn renewed(&self, granted: Granted, now: u64) -> Self {
        Self {
            access: granted.access,
            expires: granted
                .lifetime
                .map(|lifetime| now.saturating_add(lifetime)),
            refresh: granted.refresh.or_else(|| self.refresh.clone()),
            scope: granted.scope.unwrap_or_else(|| self.scope.clone()),
            ..self.clone()
        }
    }

    /// For the server at the address of this entry, and nobody else.
    pub fn access(&self) -> &str {
        &self.access
    }

    /// Whether the token ends before `then`.
    pub fn ends_before(&self, then: u64) -> bool {
        self.expires.is_some_and(|expires| expires < then)
    }

    /// The body that asks for a new token, for [`Entry::token`] and nowhere else. `None` without a
    /// refresh token.
    pub fn refresh(&self) -> Option<String> {
        Some(form(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", self.refresh.as_deref()?),
            ("client_id", self.client.as_str()),
            ("resource", &self.resource),
        ]))
    }

    /// The bodies that take back both tokens, for [`Entry::revocation`] and nowhere else. The one
    /// that lives longer is the first.
    pub fn revocations(&self) -> Vec<String> {
        let refresh = self.refresh.as_deref();
        let both = [
            ("refresh_token", refresh),
            ("access_token", Some(self.access())),
        ];
        let both = both.into_iter();
        both.filter_map(|(kind, token)| {
            Some(form(&[
                ("token", token?),
                ("token_type_hint", kind),
                ("client_id", self.client.as_str()),
            ]))
        })
        .collect()
    }

    /// `None` if it is too long to be kept.
    pub fn write(&self) -> Option<String> {
        let mut out = r#"{"version":1"#.to_owned();
        let revocation = self.revocation.as_ref().map(Url::to_string);
        for (name, value) in [
            ("issuer", Some(self.issuer.as_str())),
            ("token_endpoint", Some(&*self.token.to_string())),
            ("revocation_endpoint", revocation.as_deref()),
            ("client_id", Some(self.client.as_str())),
            ("resource", Some(&*self.resource)),
            ("scope", Some(&*self.scope.to_string())),
            ("access", Some(&*self.access)),
            ("refresh", self.refresh.as_deref()),
        ] {
            out.push_str(&format!(",\"{name}\":"));
            match value {
                Some(value) => quote(value, &mut out),
                None => out.push_str("null"),
            }
        }
        match self.expires {
            Some(expires) => out.push_str(&format!(",\"expires\":{expires}}}")),
            None => out.push_str(",\"expires\":null}"),
        }
        (out.len() <= MAX_ENTRY).then_some(out)
    }

    /// Reads the entry of the server at `address`. `None` if it is not one that [`write`](Self::write)
    /// has made for it.
    pub fn read(entry: &str, address: &Address) -> Option<Self> {
        let json = object(entry).filter(|_| entry.len() <= MAX_ENTRY)?;
        if json.member("version").and_then(Json::count) != Some(1) {
            return None;
        }
        let resource = text(&json, "resource")?;
        let of = Address::parse(resource)?;
        if of != *address && !(of.host() == address.host() && of.path() == "/") {
            return None;
        }
        // Written as `null`, so that something is wrong if it is not there.
        let maybe = |name| match json.member(name)? {
            Json::Null => Some(None),
            Json::Text(text) => Some(Some(text.as_str())),
            Json::Bool(_) | Json::Number(_) | Json::List(_) | Json::Object(_) => None,
        };
        let token = |token: &str| is_visible(token, MAX_TOKEN).then(|| token.to_owned());
        let expires = json.member("expires")?;
        let expires = match (expires, expires.count()) {
            (Json::Null, _) => None,
            (_, count) => Some(count?),
        };
        Some(Self {
            issuer: Issuer::parse(text(&json, "issuer")?)?,
            token: Url::parse(text(&json, "token_endpoint")?)?,
            revocation: match maybe("revocation_endpoint")? {
                Some(url) => Some(Url::parse(url)?),
                None => None,
            },
            client: ClientId::parse(text(&json, "client_id")?)?,
            resource: resource.to_owned(),
            scope: Scope::up_to(text(&json, "scope")?, MAX_ENTRY)?,
            access: token(text(&json, "access")?)?,
            expires,
            refresh: match maybe("refresh")? {
                Some(refresh) => Some(token(refresh)?),
                None => None,
            },
        })
    }
}

#[cfg(test)]
mod tests;
