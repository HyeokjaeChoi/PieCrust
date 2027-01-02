//! The conversation as a list of items, bounded in size.

use std::collections::VecDeque;

use piecrust_policy::display::DisplayText;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Bytes one text may hold. What comes after is counted and dropped.
const MAX_TEXT: usize = 1 << 20;
/// Bytes the whole transcript may hold. Beyond that the oldest items go.
const MAX_TRANSCRIPT: usize = 16 << 20;
/// Charged for each item on top of its text, so that empty items count too.
const ITEM_COST: usize = 256;

/// Safe text with a size limit. Reading it from another process makes it safe again.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Text {
    #[serde(serialize_with = "write_shown", deserialize_with = "read_shown")]
    shown: DisplayText,
    dropped: usize,
}

fn write_shown<S: Serializer>(shown: &DisplayText, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(shown.as_str())
}

/// Text that was made for display comes back unchanged.
fn read_shown<'de, D: Deserializer<'de>>(deserializer: D) -> Result<DisplayText, D::Error> {
    Ok(DisplayText::new(&String::deserialize(deserializer)?))
}

impl Text {
    /// For what reaches a UI beside the transcript, such as a diff. The limit holds there too.
    pub fn new(untrusted: &str) -> Self {
        let mut text = Self::default();
        text.push(untrusted);
        text
    }

    /// Costs as much as what is added, however long the text already is.
    pub(crate) fn push(&mut self, untrusted: &str) {
        let room = MAX_TEXT.saturating_sub(self.len());
        let (kept, rest) = untrusted
            .split_at_checked(untrusted.floor_char_boundary(room))
            .unwrap_or_default();
        // Once something is missing, later pieces must not close the gap unseen.
        if self.dropped == 0 {
            self.shown.push(kept);
            self.dropped = rest.len();
        } else {
            self.dropped = self.dropped.saturating_add(untrusted.len());
        }
    }

    pub fn as_str(&self) -> &str {
        self.shown.as_str()
    }

    /// Bytes left out at the end because the text was too long. A UI says so when it is not 0.
    pub fn dropped(&self) -> usize {
        self.dropped
    }

    fn len(&self) -> usize {
        self.shown.as_str().len()
    }
}

/// One thing in the transcript. Once [`is_open`](Self::is_open) is false it never changes again,
/// so a UI can keep its layout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Item {
    /// The user's message as the harness repeated it, templates expanded.
    User(Text),
    Answer(Text, Progress),
    Thinking(Text, Progress),
    Tool(Tool),
    /// An extension's question. It was dismissed, because nothing can answer one yet.
    Dismissed(Text),
    /// An extension's message to the user.
    Notice(Text),
    /// What went wrong, in the words of the harness or of an extension.
    Problem(Text),
    /// The end of what the harness wrote on its stderr, after it ended by itself.
    HarnessStderr(Text),
    /// PieCrust's own words, the only item that nothing inside the sandbox can make. Draw it so
    /// that no other item can look like it.
    Announcement(Text),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Progress {
    Streaming,
    Complete,
    /// It stopped early: aborted, an error, or the length limit.
    Cut,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tool {
    pub name: Text,
    /// The arguments as JSON text.
    pub input: Text,
    /// Replaced as a whole while the tool runs.
    pub output: Text,
    pub state: ToolState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolState {
    /// The model is writing the call, or it waits for its turn.
    Requested,
    Running,
    Succeeded,
    Failed,
    /// The run ended without a result.
    Cut,
}

impl Item {
    pub fn is_open(&self) -> bool {
        match self {
            Self::Answer(_, progress) | Self::Thinking(_, progress) => {
                *progress == Progress::Streaming
            }
            Self::Tool(tool) => matches!(tool.state, ToolState::Requested | ToolState::Running),
            Self::User(_)
            | Self::Dismissed(_)
            | Self::Notice(_)
            | Self::Problem(_)
            | Self::HarnessStderr(_)
            | Self::Announcement(_) => false,
        }
    }

    /// For an open item: what it was waiting for will not come.
    pub(crate) fn cut(&mut self) {
        match self {
            Self::Answer(_, progress) | Self::Thinking(_, progress) => *progress = Progress::Cut,
            Self::Tool(tool) => tool.state = ToolState::Cut,
            Self::User(_)
            | Self::Dismissed(_)
            | Self::Notice(_)
            | Self::Problem(_)
            | Self::HarnessStderr(_)
            | Self::Announcement(_) => {}
        }
    }

    fn cost(&self) -> usize {
        ITEM_COST + self.texts().map(Text::len).sum::<usize>()
    }
}

/// Names an item for as long as the session lives. Later items have larger ids.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ItemId(u64);

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Written")]
pub struct Transcript {
    items: VecDeque<Item>,
    /// How many items were dropped from the front.
    forgotten: u64,
    #[serde(skip_serializing)]
    cost: usize,
}

/// A transcript as it is written down. What it costs is counted, not believed.
#[derive(Deserialize)]
struct Written {
    items: VecDeque<Item>,
    forgotten: u64,
}

impl From<Written> for Transcript {
    fn from(Written { items, forgotten }: Written) -> Self {
        let cost = items.iter().map(Item::cost).sum();
        let mut transcript = Self {
            items,
            forgotten,
            cost,
        };
        transcript.shrink();
        transcript
    }
}

impl Transcript {
    /// Oldest first.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = (ItemId, &Item)> {
        self.items
            .iter()
            .enumerate()
            .map(|(at, item)| (ItemId(self.forgotten + at as u64), item))
    }

    /// Every item from this one on, oldest first. What is before it costs nothing.
    pub fn from(&self, id: ItemId) -> impl Iterator<Item = (ItemId, &Item)> {
        let at = self.place(id);
        let first = self.forgotten + at as u64;
        let items = self.items.range(at..).enumerate();
        items.map(move |(at, item)| (ItemId(first + at as u64), item))
    }

    /// Every item before this one, newest first. What is behind it costs nothing.
    pub fn before(&self, id: ItemId) -> impl Iterator<Item = (ItemId, &Item)> {
        let items = self.items.range(..self.place(id)).enumerate().rev();
        items.map(|(at, item)| (ItemId(self.forgotten + at as u64), item))
    }

    pub fn get(&self, id: ItemId) -> Option<&Item> {
        self.items.get(self.position(id)?)
    }

    /// How many items were dropped because the transcript grew too large.
    pub fn forgotten(&self) -> u64 {
        self.forgotten
    }

    /// The next item gets it.
    pub fn next_id(&self) -> ItemId {
        ItemId(self.forgotten + self.items.len() as u64)
    }

    pub(crate) fn add(&mut self, item: Item) -> ItemId {
        let id = self.next_id();
        self.cost += item.cost();
        self.items.push_back(item);
        self.shrink();
        id
    }

    /// Does nothing if the item was dropped or is no longer open.
    pub(crate) fn edit(&mut self, id: ItemId, change: impl FnOnce(&mut Item)) {
        let item = self.position(id).and_then(|at| self.items.get_mut(at));
        let Some(item) = item.filter(|item| item.is_open()) else {
            return;
        };
        self.cost -= item.cost();
        change(item);
        self.cost += item.cost();
        self.shrink();
    }

    /// Drops this item and all after it.
    pub(crate) fn cut_from(&mut self, id: ItemId) {
        if let Some(at) = self.position(id) {
            self.items.truncate(at);
            self.cost = self.items.iter().map(Item::cost).sum();
        }
    }

    fn position(&self, id: ItemId) -> Option<usize> {
        usize::try_from(id.0.checked_sub(self.forgotten)?).ok()
    }

    /// Where the item is, or the nearest place where there are items.
    fn place(&self, id: ItemId) -> usize {
        let at = usize::try_from(id.0.saturating_sub(self.forgotten));
        at.unwrap_or(usize::MAX).min(self.items.len())
    }

    fn shrink(&mut self) {
        while self.cost > MAX_TRANSCRIPT {
            let Some(oldest) = self.items.pop_front() else {
                return;
            };
            self.cost -= oldest.cost();
            self.forgotten += 1;
        }
    }
}
