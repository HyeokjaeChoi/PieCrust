use ratatui::Frame;
use ratatui::widgets::Paragraph;

fn draw(frame: &mut Frame, lines: &[String]) {
    frame.render_widget(Paragraph::new(lines.join("\n")), frame.area());
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let (tx, mut rx) = tokio::sync::mpsc::channel(16);
    tokio::spawn(async move {
        let _ = tx.send("한글 from a task".to_owned()).await;
    });
    let lines: Vec<String> = rx.recv().await.into_iter().collect();
    let mut terminal = ratatui::try_init()?;
    let drawn = terminal.draw(|frame| draw(frame, &lines)).map(|_| ());
    ratatui::restore();
    drawn
}

#[cfg(test)]
mod tests {
    use ratatui::{Terminal, backend::TestBackend};

    #[test]
    fn draws_hangul() {
        let mut terminal = Terminal::new(TestBackend::new(20, 2)).unwrap();
        terminal
            .draw(|frame| super::draw(frame, &["한글".to_owned()]))
            .unwrap();
        let buffer = terminal.backend().buffer();
        assert_eq!(buffer[(0, 0)].symbol(), "한");
        assert_eq!(buffer[(2, 0)].symbol(), "글");
    }
}
