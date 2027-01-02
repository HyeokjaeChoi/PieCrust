//! How fast bytes go through the proxy, beside how fast they go over loopback without it
//! (plan, 7.4).

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::{Duration, Instant};

use piecrust_policy::display::DisplayText;
use piecrust_policy::llm;
use piecrust_policy::makers::ANTHROPIC;
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};

use super::tunnel::{ask, connect, hello, names, read_record, server_hello};
use super::{World, world_with_llm};

const A: IpAddr = IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34));
const SENT: usize = 1 << 30;

/// Answers one hello if it is `greeted`, and then sends [`SENT`] bytes to whoever comes.
async fn source(greeted: bool) -> SocketAddr {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async move {
            let listener = TcpListener::from_std(listener.into_std().unwrap()).unwrap();
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                if greeted {
                    read_record(&mut stream).await;
                    stream.write_all(&server_hello([0xcd; 32])).await.unwrap();
                }
                let bytes = vec![7; 1 << 20];
                for _ in 0..SENT / bytes.len() {
                    if stream.write_all(&bytes).await.is_err() {
                        break;
                    }
                }
            }
        });
    });
    address
}

/// Reads on a thread of its own, as a program outside the session process does.
async fn taken(stream: TcpStream) -> f64 {
    let mut stream = stream.into_std().unwrap();
    stream.set_nonblocking(false).unwrap();
    let read = move || {
        let mut buffer = vec![0; 1 << 20];
        let mut left = SENT;
        let begun = Instant::now();
        while left > 0 {
            let read = std::io::Read::read(&mut stream, &mut buffer).unwrap();
            assert!(read > 0);
            left -= read;
        }
        SENT as f64 / begun.elapsed().as_secs_f64() / 1e9
    };
    tokio::task::spawn_blocking(read).await.unwrap()
}

#[tokio::test]
async fn budget_report_tunnel_beside_loopback() {
    let plain = source(false).await;
    let world = World::new(
        "domains = ['a.example']",
        names(&[("a.example.", &[A])], source(true).await),
    )
    .await;
    let (mut alone, mut through) = (Vec::new(), Vec::new());
    for _ in 0..5 {
        alone.push(taken(TcpStream::connect(plain).await.unwrap()).await);
        let (status, mut stream) = ask(&world, &connect(&world, "a.example:443")).await;
        assert_eq!(status, 200);
        stream.write_all(&hello("a.example")).await.unwrap();
        read_record(&mut stream).await;
        through.push(taken(stream).await);
    }
    alone.sort_by(f64::total_cmp);
    through.sort_by(f64::total_cmp);
    println!("measure: loopback, GB/s: {alone:.2?}");
    println!("measure: through a tunnel of the proxy, GB/s: {through:.2?}");
}

/// The body of a conversation with this many bytes of text, as pi sends it.
fn conversation(bytes: usize) -> String {
    let text = "한글과 English가 섞인 줄입니다. let x = '1';\\n".repeat(20);
    let turns = (0..bytes / text.len()).map(|turn| {
        let role = if turn % 2 == 0 { "user" } else { "assistant" };
        format!(r#"{{"role":"{role}","content":[{{"type":"text","text":"{text}"}}]}}"#)
    });
    let messages: Vec<String> = turns.collect();
    let model = "claude-opus-5-5";
    format!(
        r#"{{"model":"{model}","max_tokens":32000,"stream":true,"messages":[{}]}}"#,
        messages.join(",")
    )
}

/// What the policy does with a request, which pi sends whole for each answer.
#[tokio::test]
async fn budget_report_request_of_a_long_conversation() {
    let (world, _seen) = world_with_llm(super::OK).await;
    for bytes in [100_000, 1_000_000, 4_000_000] {
        let body = conversation(bytes);
        let headers = world.pi(body.len());
        let headers: Vec<(&str, &[u8])> = headers
            .iter()
            .map(|(name, value)| (*name, value.as_bytes()))
            .collect();
        let request = llm::Request {
            method: "POST",
            target: "/v1/messages?beta=true",
            headers: &headers,
            body: body.as_bytes(),
        };
        let mut times: Vec<Duration> = Vec::new();
        for _ in 0..21 {
            let begun = Instant::now();
            let checked = llm::check(&ANTHROPIC, &request, &world.spending.rules());
            times.push(begun.elapsed());
            assert!(checked.is_ok());
        }
        times.sort_unstable();
        println!(
            "measure: policy on a request of {} bytes: median {:?}, max {:?}",
            body.len(),
            times[10],
            times[20]
        );
    }
}

/// Every text of a model or a tool goes through this, in each UI again.
#[test]
fn budget_report_text_is_made_safe() {
    for (name, line) in [
        ("English", "Some words in English, { let x = 1; }\n"),
        ("Hangul", "한글로 쓴 글이 조금 있습니다\n"),
        ("other letters", "Çok güzel, žluťoučký kůň → ελληνικά\n"),
    ] {
        let text = line.repeat((16 << 20) / line.len());
        let mut times = Vec::new();
        for _ in 0..11 {
            let begun = Instant::now();
            let shown = DisplayText::new(&text);
            times.push(begun.elapsed());
            assert_eq!(shown.as_str().len(), text.len());
        }
        times.sort_unstable();
        let speed = text.len() as f64 / 1e6 / times[5].as_secs_f64();
        println!("measure: text made safe, {name}: {speed:.0} MB/s");
    }
}
