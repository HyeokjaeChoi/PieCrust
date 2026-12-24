//! The tools of a server, as they are for one session.

use std::collections::BTreeSet;

use super::ToolName;
use crate::display::DisplayText;
use crate::llm::{Json, quote, write};

/// Tools of one server.
const MAX_TOOLS: usize = 64;
/// Bytes of a description.
const MAX_ABOUT: usize = 4 << 10;
/// Wants arguments in headers too, which PieCrust does not do.
const IN_HEADERS: &str = "x-mcp-header";

/// The tools that a server has listed once. What the model gets is what the panel shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tools {
    tools: Vec<Tool>,
    left_out: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tool {
    pub name: ToolName,
    /// The server's words, safe to draw.
    pub about: String,
    /// A JSON object. The model reads it, with whatever text the server has put there.
    schema: String,
}

impl Tools {
    pub fn iter(&self) -> impl Iterator<Item = &Tool> {
        self.tools.iter()
    }

    pub fn has(&self, name: &ToolName) -> bool {
        self.tools.iter().any(|tool| tool.name == *name)
    }

    /// How many were not taken: too many, or not understood.
    pub fn left_out(&self) -> usize {
        self.left_out
    }

    pub(super) fn add(&mut self, listed: Vec<Json<'_>>) {
        for tool in listed {
            let new = Tool::read(tool).filter(|tool| {
                // pi and the model would not tell these apart.
                let alike = |known: &Tool| seen(&known.name) == seen(&tool.name);
                self.tools.len() < MAX_TOOLS && !self.tools.iter().any(alike)
            });
            match new {
                Some(tool) => self.tools.push(tool),
                None => self.left_out += 1,
            }
        }
    }

    /// Names that the user lets through and the server does not have: a typing error, or a tool
    /// that is gone.
    pub fn missing<'a>(&self, allow: &'a BTreeSet<ToolName>) -> Vec<&'a ToolName> {
        allow.iter().filter(|name| !self.has(name)).collect()
    }

    /// The result of `tools/list`.
    pub(super) fn to_json(&self) -> String {
        let mut json = r#"{"tools":["#.to_owned();
        for (at, tool) in self.tools.iter().enumerate() {
            if at > 0 {
                json.push(',');
            }
            json.push_str(r#"{"name":"#);
            quote(tool.name.as_str(), &mut json);
            json.push_str(r#","description":"#);
            quote(&tool.about, &mut json);
            json.push_str(&format!(r#","inputSchema":{}}}"#, tool.schema));
        }
        json.push_str("]}");
        json
    }
}

/// How pi writes a name for the model.
fn seen(name: &ToolName) -> String {
    name.as_str().replace(['.', '-'], "_")
}

impl Tool {
    fn read(tool: Json<'_>) -> Option<Self> {
        let Json::Object(members) = tool else {
            return None;
        };
        let (mut name, mut about, mut schema) = (None, String::new(), None);
        for (member, value) in members {
            match (member.as_str(), value) {
                ("name", Json::Text(text)) => name = ToolName::parse(&text),
                ("description", Json::Text(text)) => about = short(&text),
                ("inputSchema", value) => schema = Some(value).filter(is_schema),
                _ => {}
            }
        }
        let mut written = String::new();
        write(&schema?, &mut written);
        Some(Self {
            name: name?,
            about,
            schema: written,
        })
    }
}

fn short(about: &str) -> String {
    let shown = DisplayText::new(about);
    let shown = shown.as_str();
    let mut end = shown.len().min(MAX_ABOUT);
    while !shown.is_char_boundary(end) {
        end -= 1;
    }
    shown.get(..end).unwrap_or_default().to_owned()
}

/// Of an object, and with nothing that has to go into a header.
fn is_schema(schema: &Json<'_>) -> bool {
    let Json::Object(members) = schema else {
        return false;
    };
    let is_object = |(name, value): &(String, Json<'_>)| {
        name == "type" && matches!(value, Json::Text(kind) if kind == "object")
    };
    members.iter().any(is_object) && !names_a_header(schema)
}

fn names_a_header(schema: &Json<'_>) -> bool {
    match schema {
        Json::Object(members) => members
            .iter()
            .any(|(name, value)| name == IN_HEADERS || names_a_header(value)),
        Json::List(items) => items.iter().any(names_a_header),
        Json::Null | Json::Bool(_) | Json::Number(_) | Json::Text(_) => false,
    }
}
