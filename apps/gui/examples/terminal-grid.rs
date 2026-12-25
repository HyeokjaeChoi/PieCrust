//! Throwaway: how long a frame of a 200x60 terminal takes. MODE=grid|rich, WHAT=latin|hangul|mixed|scroll
use std::rc::Rc;
use std::time::Duration;

use rune::el::{GridRow, grid};
use rune::{AppSpec, Color, Cx, El, Span, TextStyle, col, rich};

const COLS: usize = 200;
const ROWS: usize = 60;

struct State {
    tick: usize,
    last: f64,
    grid: bool,
    inline: bool,
    what: String,
    rows: Vec<Rc<GridRow>>,
    cell: f32,
}

const INKS: [Color; 6] = [
    Color {
        r: 0.8,
        g: 0.2,
        b: 0.2,
        a: 1.0,
    },
    Color {
        r: 0.2,
        g: 0.7,
        b: 0.2,
        a: 1.0,
    },
    Color {
        r: 0.7,
        g: 0.6,
        b: 0.1,
        a: 1.0,
    },
    Color {
        r: 0.2,
        g: 0.4,
        b: 0.9,
        a: 1.0,
    },
    Color {
        r: 0.7,
        g: 0.2,
        b: 0.7,
        a: 1.0,
    },
    Color {
        r: 0.1,
        g: 0.1,
        b: 0.1,
        a: 1.0,
    },
];

fn style() -> TextStyle {
    TextStyle::new(12.0, 400.0).lh(18.0).mono()
}

fn spans(text: &str, seed: usize) -> Vec<Span> {
    // Ten runs of other colours in each line, some bold, some on a colour.
    let ends: Vec<usize> = text
        .char_indices()
        .map(|(at, _)| at)
        .chain([text.len()])
        .collect();
    let step = (ends.len() - 1).div_ceil(10);
    ends.windows(step + 1)
        .step_by(step)
        .enumerate()
        .map(|(index, piece)| {
            let mut span = Span::new(piece[0], piece[step]).color(INKS[(index + seed) % 6]);
            if index % 3 == 0 {
                span = span.bold();
            }
            span
        })
        .collect()
}

fn latin(seed: usize) -> String {
    (0..COLS)
        .map(|at| char::from(33 + ((at * 7 + seed * 13) % 90) as u8))
        .collect()
}

fn hangul(seed: usize) -> Vec<char> {
    (0..COLS / 2)
        .map(|at| {
            char::from_u32(0xAC00 + ((at * 37 + seed * 101) % 2350) as u32 * 4)
                .unwrap_or(char::REPLACEMENT_CHARACTER)
        })
        .collect()
}

fn signs(state: &State, seed: usize) -> Vec<char> {
    let from = |first: u32, count: usize| {
        (0..COLS / 2)
            .map(move |at| {
                char::from_u32(first + ((at * 37 + seed * 101) % count) as u32)
                    .unwrap_or(char::REPLACEMENT_CHARACTER)
            })
            .collect::<Vec<_>>()
    };
    match state.what.as_str() {
        "han" => from(0x4E00, 20000),
        "emoji" => from(0x1F300, 0x1F5),
        "blend" => (0..COLS / 2)
            .map(|at| ['가', '漢', '🍕', '힣', 'あ', '！'][(at + seed) % 6])
            .collect(),
        _ => hangul(seed),
    }
}

fn one(state: &State, seed: usize, wide: bool) -> Rc<GridRow> {
    if !wide {
        let text = latin(seed);
        let spans = spans(&text, seed);
        let row = GridRow::new(text, spans, style()).fill(
            (seed % 100) as u16,
            (seed % 100 + 40) as u16,
            Color {
                r: 0.9,
                g: 0.95,
                b: 0.85,
                a: 1.0,
            },
        );
        return Rc::new(row);
    }
    if state.inline {
        let text: String = signs(state, seed).into_iter().collect();
        let spans = spans(&text, seed);
        return Rc::new(GridRow::new(text, spans, style()));
    }
    let mut row = GridRow::new(" ".repeat(COLS), Vec::new(), style());
    for (at, c) in signs(state, seed).into_iter().enumerate() {
        row = row.cell(
            at as u16 * 2,
            2,
            c.to_string(),
            style(),
            INKS[(at / 10 + seed) % 6],
        );
    }
    Rc::new(row)
}

fn wide(state: &State, row: usize) -> bool {
    match state.what.as_str() {
        "hangul" | "han" | "emoji" | "blend" => true,
        "mixed" => row.is_multiple_of(2),
        _ => false,
    }
}

fn poll(state: &mut State, now: f64, tx: &mut rune::Tx) -> bool {
    tx.wake_after(Duration::from_millis(50));
    if now - state.last < 0.049 {
        return false;
    }
    state.last = now;
    state.tick += 1;
    if !state.grid {
        return true;
    }
    if state.what == "scroll" && state.rows.len() == ROWS {
        state.rows.remove(0);
        let row = one(state, state.tick, state.tick.is_multiple_of(2));
        state.rows.push(row);
    } else {
        state.rows = (0..ROWS)
            .map(|row| one(state, row + state.tick * 61, wide(state, row)))
            .collect();
    }
    true
}

fn view(state: &State, _: &mut Cx<State>) -> El {
    if state.grid {
        return col().w_full().h_full().child(
            grid(COLS as u16, state.cell, 18.0, state.rows.clone())
                .grid_caret(5, 5)
                .grid_caret_color(INKS[3]),
        );
    }
    col().w_full().h_full().children((0..ROWS).map(|row| {
        let seed = row + state.tick * 61;
        let text: String = if wide(state, row) {
            hangul(seed).into_iter().collect()
        } else {
            latin(seed)
        };
        let spans = spans(&text, seed);
        rich(text, spans).font(style()).nowrap().h(18.0)
    }))
}

fn main() {
    #[expect(
        clippy::disallowed_methods,
        reason = "a development benchmark; the UI itself reads none"
    )]
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    let state = State {
        tick: 0,
        last: -1.0,
        grid: var("MODE") != "rich",
        inline: var("MODE") == "inline",
        what: var("WHAT"),
        rows: Vec::new(),
        cell: 6.0,
    };
    AppSpec {
        fonts: &[
            include_bytes!("../fonts/Pretendard-Regular.otf"),
            include_bytes!("../fonts/D2Coding.ttf"),
        ],
        families: (
            "Pretendard",
            "D2Coding, ui-monospace, monospace, Pretendard",
        ),
        poll: Some(poll),
        ..AppSpec::without_init("grid", (1220.0, 1090.0), view)
    }
    .with_state(state)
    .run();
}
