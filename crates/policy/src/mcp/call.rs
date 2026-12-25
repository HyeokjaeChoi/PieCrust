//! One `tools/call`: whether it is asked about, and the only text of it that goes out.

use std::fmt;

use super::message::Params;
use super::tools::Tools;
use super::{Address, Name, Remote, ToolName};
use crate::approval::Approved;
use crate::display::quote_visibly;
use crate::llm::{Json, parse, write_with};

/// A call of a tool of a remote server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpCall {
    server: Name,
    address: Address,
    tool: ToolName,
    arguments: String,
}

/// A call of a tool that the user has written into `allow`. Only [`decide`] makes one.
#[derive(Debug, PartialEq, Eq)]
#[must_use]
pub struct AllowedCall(McpCall);

#[derive(Debug, PartialEq, Eq)]
pub enum Decision {
    Ask(McpCall),
    Allowed(AllowedCall),
}

/// Why a call goes nowhere, in words for the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    NoName,
    /// The server did not list it in this session.
    NotListed,
    Arguments,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoName => "it names no tool",
            Self::NotListed => "the server has listed no tool with this name in this session",
            Self::Arguments => "its arguments are not an object",
        })
    }
}

/// Reads a call from inside. Whatever it has beside the name and the arguments ends here.
pub fn decide(
    server: &Name,
    remote: &Remote,
    tools: &Tools,
    params: Params<'_>,
) -> Result<Decision, Refusal> {
    let Json::Object(members) = params.0 else {
        return Err(Refusal::NoName);
    };
    let (mut name, mut arguments) = (None, Json::Object(Vec::new()));
    for (member, value) in members {
        match (member.as_str(), value) {
            ("name", Json::Text(text)) => name = Some(text),
            ("arguments", value) => arguments = value,
            _ => {}
        }
    }
    let name = name.ok_or(Refusal::NoName)?;
    let tool = ToolName::parse(&name).filter(|tool| tools.has(tool));
    let tool = tool.ok_or(Refusal::NotListed)?;
    let allowed = remote.allow.contains(&tool);
    let call = McpCall {
        server: server.clone(),
        address: remote.address.clone(),
        tool,
        arguments: written(&arguments).ok_or(Refusal::Arguments)?,
    };
    Ok(if allowed {
        Decision::Allowed(AllowedCall(call))
    } else {
        Decision::Ask(call)
    })
}

/// The arguments in the one form that is shown, recorded and sent.
fn written(arguments: &Json<'_>) -> Option<String> {
    let Json::Object(_) = arguments else {
        return None;
    };
    let mut text = String::new();
    write_with(arguments, &mut text, quote_visibly);
    Some(text)
}

impl McpCall {
    pub fn server(&self) -> &Name {
        &self.server
    }

    pub fn address(&self) -> &Address {
        &self.address
    }

    pub fn tool(&self) -> &ToolName {
        &self.tool
    }

    /// One line of JSON that every screen draws as it is.
    pub fn arguments(&self) -> &str {
        &self.arguments
    }

    /// For the journal. [`from_fields`](Self::from_fields) reads it.
    pub fn fields(&self) -> [String; 4] {
        [
            self.server.to_string(),
            self.address.to_string(),
            self.tool.to_string(),
            self.arguments.clone(),
        ]
    }

    pub fn from_fields(fields: [&str; 4]) -> Option<Self> {
        let [server, address, tool, arguments] = fields;
        let call = Self {
            server: Name::parse(server)?,
            address: Address::parse(address)?,
            tool: ToolName::parse(tool)?,
            arguments: written(&parse(arguments).ok()?)?,
        };
        (call.fields() == fields).then_some(call)
    }
}

/// What a call needs to be sent: the user's yes to this very call, or a name in `allow`.
pub trait Permitted: sealed::Sealed {
    fn call(&self) -> &McpCall;
}

mod sealed {
    pub trait Sealed {}
    impl Sealed for super::AllowedCall {}
    impl Sealed for super::Approved<super::McpCall> {}
}

impl Permitted for AllowedCall {
    fn call(&self) -> &McpCall {
        &self.0
    }
}

impl Permitted for Approved<McpCall> {
    fn call(&self) -> &McpCall {
        self.value()
    }
}
