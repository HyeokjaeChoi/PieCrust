//! The records and answers in which pi says how it is doing: model, usage, compaction, retries.

use piecrust_core::Text;
use piecrust_core::status::{
    Command, CommandOrigin, Compacted, Compacting, Context, Effort, Model, Report, Retry, Usage,
};
use serde::Deserialize;
use serde_json::value::RawValue;

use crate::Rejected;
use crate::rpc::parse;

/// The only one that a session has an address and a token for. What pi knows of others cannot be
/// used, so it is not offered.
pub(crate) const PROVIDER: &str = "anthropic";

/// `None` for a type that is not known here either.
pub(crate) fn record(kind: &str, line: &str) -> Result<Option<Report>, Rejected> {
    Ok(Some(match kind {
        "thinking_level_changed" => {
            Report::Effort(parse::<Level>(line, "thinking_level_changed")?.level)
        }
        "compaction_start" => {
            let record: CompactionStart<'_> = parse(line, "compaction_start")?;
            Report::Compacting(match record.reason {
                "manual" => Compacting::Ordered,
                _ => Compacting::Full,
            })
        }
        "compaction_end" => {
            let record: CompactionEnd = parse(line, "compaction_end")?;
            Report::Compacted(match (record.error, record.result) {
                (Some(why), _) => Compacted::Failed(not_compacted(&why)),
                (None, Some(result)) => Compacted::Done {
                    before: result.before,
                    after: result.after,
                },
                (None, None) => Compacted::Stopped,
            })
        }
        "auto_retry_start" => retry(line, "auto_retry_start")?,
        "summarization_retry_scheduled" => retry(line, "summarization_retry_scheduled")?,
        "auto_retry_end" | "summarization_retry_finished" => Report::Retried,
        _ => return Ok(None),
    }))
}

fn retry(line: &str, kind: &'static str) -> Result<Report, Rejected> {
    let record: RetryStart = parse(line, kind)?;
    Ok(Report::Retrying(Retry {
        attempt: record.attempt,
        most: record.most,
        reason: Text::new(&record.reason),
    }))
}

/// What a command that worked has answered. `None` if nobody asked for it.
pub(crate) fn answer(command: &str, data: Option<&RawValue>) -> Result<Option<Report>, Rejected> {
    const KIND: &str = "response";
    let data = || data.map(RawValue::get).ok_or(Rejected::Malformed(KIND));
    Ok(Some(match command {
        "get_state" => {
            let state: State = parse(data()?, KIND)?;
            Report::Uses {
                model: state.model.and_then(PiModel::offered),
                effort: state.effort,
            }
        }
        "get_available_models" => {
            let models = parse::<Models>(data()?, KIND)?.models;
            Report::Models(models.into_iter().filter_map(PiModel::offered).collect())
        }
        "get_available_thinking_levels" => Report::Efforts(parse::<Levels>(data()?, KIND)?.levels),
        "set_model" => Report::Switched,
        "get_commands" => {
            let commands = parse::<Commands>(data()?, KIND)?.commands.into_iter();
            let commands = commands.map(|command| Command {
                name: Text::new(&command.name),
                about: Text::new(&command.description),
                origin: command.origin(),
            });
            Report::Commands(commands.collect())
        }
        "get_session_stats" => {
            let Stats {
                tokens,
                cost,
                context,
            } = parse(data()?, KIND)?;
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "it stops at the ends, and no number is 0"
            )]
            let cost = (cost * 1e6).round() as u64;
            Report::Usage(Usage {
                input: tokens.input,
                output: tokens.output,
                cache_read: tokens.cache_read,
                cache_write: tokens.cache_write,
                cost,
                context: context.map(|context| Context {
                    tokens: context.tokens,
                    window: context.window,
                }),
            })
        }
        _ => return Ok(None),
    }))
}

#[derive(Deserialize)]
struct Level {
    level: Effort,
}

#[derive(Deserialize)]
struct Levels {
    levels: Vec<Effort>,
}

/// The two that a user meets who asks for it, and the rest as pi says it.
fn not_compacted(why: &str) -> String {
    match why.strip_prefix("Compaction failed: ").unwrap_or(why) {
        "Nothing to compact (session too small)" => {
            "아직 압축할 만큼 대화가 길지 않습니다".to_owned()
        }
        "Already compacted" => "대화를 이미 압축했습니다".to_owned(),
        why => format!("대화를 압축하지 못했습니다: {why}"),
    }
}

#[derive(Deserialize)]
struct CompactionStart<'a> {
    reason: &'a str,
}

#[derive(Deserialize)]
struct CompactionEnd {
    #[serde(rename = "errorMessage")]
    error: Option<String>,
    result: Option<CompactionResult>,
}

#[derive(Deserialize)]
struct CompactionResult {
    #[serde(rename = "tokensBefore")]
    before: u64,
    #[serde(rename = "estimatedTokensAfter")]
    after: Option<u64>,
}

#[derive(Deserialize)]
struct RetryStart {
    attempt: u32,
    #[serde(rename = "maxAttempts")]
    most: u32,
    #[serde(rename = "errorMessage")]
    reason: String,
}

#[derive(Deserialize)]
struct State {
    model: Option<PiModel>,
    #[serde(rename = "thinkingLevel")]
    effort: Effort,
}

#[derive(Deserialize)]
struct Models {
    models: Vec<PiModel>,
}

#[derive(Deserialize)]
struct PiModel {
    id: String,
    name: String,
    provider: String,
}

impl PiModel {
    fn offered(self) -> Option<Model> {
        (self.provider == PROVIDER).then(|| Model {
            id: Text::new(&self.id),
            name: Text::new(&self.name),
        })
    }
}

#[derive(Deserialize)]
struct Commands {
    commands: Vec<PiCommand>,
}

#[derive(Deserialize)]
struct PiCommand {
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default, rename = "sourceInfo")]
    source_info: SourceInfo,
}

#[derive(Default, Deserialize)]
struct SourceInfo {
    #[serde(default)]
    path: String,
}

impl PiCommand {
    /// The folders into which the session process copies what the user and the workspace have.
    fn origin(&self) -> CommandOrigin {
        let in_folder = |folder| self.source_info.path.contains(folder);
        if in_folder("/ro/commands/") {
            CommandOrigin::MyCommand
        } else if in_folder("/ro/skills/own/") {
            CommandOrigin::MySkill
        } else if in_folder("/ro/skills/folder/") {
            CommandOrigin::FolderSkill
        } else {
            CommandOrigin::Harness
        }
    }
}

#[derive(Deserialize)]
struct Stats {
    tokens: Tokens,
    /// In US dollars, from the prices that pi has.
    cost: f64,
    #[serde(rename = "contextUsage")]
    context: Option<ContextUsage>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Tokens {
    input: u64,
    output: u64,
    cache_read: u64,
    cache_write: u64,
}

#[derive(Deserialize)]
struct ContextUsage {
    tokens: Option<u64>,
    #[serde(rename = "contextWindow")]
    window: u64,
}
