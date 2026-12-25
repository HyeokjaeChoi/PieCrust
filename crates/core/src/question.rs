//! A question that the model puts to the user with a tool of our extension. All of it is reported
//! from inside the sandbox, also that there is a question: it can ask, and it approves nothing.

use serde::{Deserialize, Serialize};

use crate::Text;

const MOST_CHOICES: usize = 4;
/// Bytes of the question, and of each choice.
const MOST_ASKED: usize = 2 << 10;
const MOST_CHOICE: usize = 400;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asked {
    /// What the answer has to name, so that it cannot answer a later question.
    pub id: String,
    pub text: Text,
    /// At most four, each one line.
    pub choices: Vec<Text>,
}

impl Asked {
    pub(crate) fn new(id: String, text: &str, choices: &[String]) -> Self {
        let cut = |text: &str, most| {
            let kept = text.get(..text.floor_char_boundary(most));
            Text::new(kept.unwrap_or_default())
        };
        let line = |choice: &String| cut(&choice.replace(['\n', '\r'], " "), MOST_CHOICE);
        Self {
            id,
            text: cut(text, MOST_ASKED),
            choices: choices.iter().take(MOST_CHOICES).map(line).collect(),
        }
    }
}
