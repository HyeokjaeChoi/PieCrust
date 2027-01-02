//! The arguments after `piecrust`, when one of them is `-p`.

use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

use piecrust_core::cost;
use piecrust_core::images::{self, By};
use piecrust_core::status::Effort;

/// How `piecrust -p` is called.
pub const USAGE: &str = "\
piecrust -p <글>       화면 없이 글 하나를 실행하고 답만 출력합니다. 승인이 필요한 일은 모두 거절합니다
  글을 빼거나 -p - 이면 표준 입력에서 읽습니다
  --continue           이 폴더의 마지막 세션을 이어서 합니다
  --resume <ID>        그 세션을 이어서 합니다
  --model <ID>         모델
  --effort <강도>      off, minimal, low, medium, high, xhigh, max
  --timeout <시간>     30s, 10m, 2h. 넘으면 멈춥니다
  --max-cost <달러>    이 실행의 비용 한도. 추정한 비용이 넘을 수 있는 요청은 보내지 않고 멈춥니다.
                       세션에 정해 둔 한도를 바꾸고, 실행이 끝나도 남습니다
  --web-search         이 실행에서 웹 검색을 켭니다. 에이전트가 정한 검색어가 묻지 않고 Anthropic과
                       미국의 검색 회사로 나갑니다. OpenAI의 모델을 쓰거나 Anthropic의 키가
                       없으면 OpenAI로 나갑니다. 1,000번에 $10이 듭니다
  --images <회사>      이 실행에서 이미지 만들기를 켭니다. xai, openai, google 중 하나입니다.
                       에이전트가 쓴 설명이 묻지 않고 그 회사로 나가고, 그림이 이 폴더에 새
                       파일로 들어옵니다. 한 장에 약 $0.04가 듭니다. 비용 한도가 있으면 xai만
                       만듭니다
  --json               한 줄에 사건 하나씩 JSON으로 출력합니다
  종료 코드            0 끝남, 1 실패, 2 잘못된 인수, 3 거절한 것이 있음, 4 한도, 130/143 중단

  실행하지 않고 예약 파일을 출력합니다. 설치는 하지 않습니다
  --at <HH:MM>         매일 그 시각
  --every <시간>       그 간격마다
  --launchd, --systemd 형식. 없으면 이 운영체제의 것
  --out <폴더>         출력하는 대신 그 폴더에 씁니다. 샌드박스가 쓸 수 있는 곳은 안 됩니다";

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Args {
    /// `None`: read from stdin.
    pub(crate) prompt: Option<String>,
    pub(crate) session: Which,
    pub(crate) model: Option<String>,
    pub(crate) effort: Option<Effort>,
    pub(crate) timeout: Option<Duration>,
    /// In millionths of a US dollar.
    pub(crate) max_cost: Option<u64>,
    pub(crate) web_search: bool,
    /// Who makes them, by its id.
    pub(crate) images: Option<&'static By>,
    pub(crate) json: bool,
    pub(crate) schedule: Option<Schedule>,
    /// The options that a scheduled run takes along.
    pub(crate) carried: Vec<String>,
}

#[derive(Debug, Default, PartialEq)]
pub(crate) enum Which {
    #[default]
    New,
    Last,
    Id(String),
}

#[derive(Debug, PartialEq)]
pub(crate) struct Schedule {
    pub(crate) when: When,
    pub(crate) systemd: bool,
    pub(crate) out: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum When {
    Daily {
        hour: u8,
        minute: u8,
    },
    /// In seconds.
    Every(u64),
}

/// An error is a sentence for the user.
pub(crate) fn read(arguments: &[OsString]) -> Result<Args, String> {
    let words: Vec<&str> = arguments
        .iter()
        .map(|word| word.to_str().ok_or("인수가 UTF-8이 아닙니다"))
        .collect::<Result<_, _>>()?;
    let mut words = words.into_iter().peekable();
    let mut args = Args::default();
    let (mut when, mut systemd, mut out) = (None, None, None);
    let mut print = false;
    while let Some(option) = words.next() {
        let mut value = || {
            let value = words.next();
            value.ok_or_else(|| format!("{option}: 값이 없습니다"))
        };
        match option {
            "-p" => {
                print = true;
                // One dash is a prompt, a list in Markdown for example.
                if let Some(word) = words.next_if(|word| !word.starts_with("--")) {
                    args.prompt = (word != "-").then(|| word.to_owned());
                }
            }
            "--continue" => args.session = one_session(&args.session, Which::Last)?,
            "--resume" => {
                let id = Which::Id(value()?.to_owned());
                args.session = one_session(&args.session, id)?;
            }
            "--model" => args.model = Some(value()?.to_owned()),
            "--effort" => args.effort = Some(effort(value()?)?),
            "--timeout" => args.timeout = Some(Duration::from_secs(seconds(value()?)?)),
            "--max-cost" => {
                let word = value()?;
                let cost = cost::amount(word);
                let wrong = || format!("{word}: 비용은 0.5 처럼 달러로 씁니다");
                args.max_cost = Some(cost.ok_or_else(wrong)?);
            }
            "--web-search" => args.web_search = true,
            "--images" => {
                let word = value()?;
                let all = images::PAINTERS.map(|by| by.maker.id).join(", ");
                let wrong = || format!("{word}: 이미지를 만드는 회사가 아닙니다. 있는 것: {all}");
                args.images = Some(images::named(word).ok_or_else(wrong)?);
            }
            "--json" => args.json = true,
            "--at" => when = Some(daily(value()?)?),
            "--every" => when = Some(When::Every(seconds(value()?)?)),
            "--launchd" => systemd = Some(false),
            "--systemd" => systemd = Some(true),
            "--out" => out = Some(PathBuf::from(value()?)),
            _ => return Err(format!("{option}: -p와 함께 쓸 수 없는 인수입니다")),
        }
    }
    if !print {
        return Err("-p가 없습니다".to_owned());
    }
    args.schedule = match when {
        Some(when) => Some(Schedule {
            when,
            systemd: systemd.unwrap_or(!cfg!(target_os = "macos")),
            out,
        }),
        None if systemd.is_some() || out.is_some() => {
            return Err("예약하려면 --at 이나 --every 가 필요합니다".to_owned());
        }
        None => None,
    };
    args.carried = carried(&args);
    Ok(args)
}

fn one_session(before: &Which, now: Which) -> Result<Which, String> {
    if *before == Which::New {
        Ok(now)
    } else {
        Err("--continue 와 --resume 은 하나만 씁니다".to_owned())
    }
}

fn carried(args: &Args) -> Vec<String> {
    let mut carried = Vec::new();
    let mut put = |option: &str, value: String| carried.extend([option.to_owned(), value]);
    if let Some(model) = &args.model {
        put("--model", model.clone());
    }
    if let Some(effort) = args.effort {
        put("--effort", effort_name(effort).to_owned());
    }
    // Nobody watches a scheduled run that hangs.
    let timeout = args.timeout.map_or(3600, |timeout| timeout.as_secs());
    put("--timeout", format!("{timeout}s"));
    if let Some(cost) = args.max_cost {
        put(
            "--max-cost",
            format!("{}.{:06}", cost / 1_000_000, cost % 1_000_000),
        );
    }
    if args.web_search {
        carried.push("--web-search".to_owned());
    }
    if let Some(by) = args.images {
        carried.extend(["--images".to_owned(), by.maker.id.to_owned()]);
    }
    match &args.session {
        Which::New => {}
        Which::Last => carried.push("--continue".to_owned()),
        Which::Id(id) => carried.extend(["--resume".to_owned(), id.clone()]),
    }
    if args.json {
        carried.push("--json".to_owned());
    }
    carried
}

const EFFORTS: [(&str, Effort); 7] = [
    ("off", Effort::Off),
    ("minimal", Effort::Minimal),
    ("low", Effort::Low),
    ("medium", Effort::Medium),
    ("high", Effort::High),
    ("xhigh", Effort::XHigh),
    ("max", Effort::Max),
];

fn effort(word: &str) -> Result<Effort, String> {
    let found = EFFORTS.iter().find(|(name, _)| *name == word);
    found
        .map(|(_, effort)| *effort)
        .ok_or_else(|| format!("{word}: 모르는 추론 강도입니다"))
}

fn effort_name(effort: Effort) -> &'static str {
    let found = EFFORTS.iter().find(|(_, other)| *other == effort);
    found.map_or("off", |(name, _)| name)
}

/// `90`, `90s`, `10m` or `2h`.
fn seconds(word: &str) -> Result<u64, String> {
    let (number, unit) = match word.char_indices().next_back() {
        Some((at, unit @ ('s' | 'm' | 'h'))) => (word.get(..at), unit),
        _ => (Some(word), 's'),
    };
    let unit = match unit {
        'm' => 60,
        'h' => 3600,
        _ => 1,
    };
    let number = number.and_then(|number| number.parse::<u64>().ok());
    let seconds = number.and_then(|number| number.checked_mul(unit));
    // A year is more than any run, and keeps the arithmetic with clocks whole.
    seconds
        .filter(|seconds| (1..=366 * 86400).contains(seconds))
        .ok_or_else(|| format!("{word}: 시간은 30s, 10m, 2h 처럼 씁니다"))
}

fn daily(word: &str) -> Result<When, String> {
    let time = word.split_once(':').and_then(|(hour, minute)| {
        let hour = hour.parse::<u8>().ok().filter(|hour| *hour < 24)?;
        let minute = minute.parse::<u8>().ok().filter(|minute| *minute < 60)?;
        Some(When::Daily { hour, minute })
    });
    time.ok_or_else(|| format!("{word}: 시각은 09:30 처럼 씁니다"))
}

#[cfg(test)]
mod tests {
    use piecrust_core::search;

    use super::*;

    fn of(words: &[&str]) -> Result<Args, String> {
        read(&words.iter().map(OsString::from).collect::<Vec<_>>())
    }

    /// The option is all of the user's yes, so who gets the words stands beside it.
    #[test]
    fn cp27_headless_run_searches_unasked_or_does_not_say_who_gets_the_words() {
        for other in [&["-p", "x"][..], &["-p", "x", "--every", "30m"]] {
            let args = of(other).unwrap();
            assert!(!args.web_search, "{other:?}");
            assert!(!args.carried.contains(&"--web-search".to_owned()));
        }
        assert!(of(&["-p", "x", "--web-search"]).unwrap().web_search);
        let about = USAGE.split("--web-search").nth(1).unwrap();
        let about = about.split("--json").next().unwrap();
        for by in search::SEARCHERS {
            assert!(about.contains(by.maker.name), "{about}");
        }
    }

    #[test]
    fn cp35_headless_run_makes_images_unasked_or_does_not_say_who_gets_the_description() {
        for other in [&["-p", "x"][..], &["-p", "x", "--every", "30m"]] {
            let args = of(other).unwrap();
            assert_eq!(args.images, None, "{other:?}");
            assert!(!args.carried.contains(&"--images".to_owned()));
        }
        // A name that is no company of the table turns on nobody, also not another one.
        for wrong in [
            &["-p", "x", "--images"][..],
            &["-p", "x", "--images", "minimax"],
        ] {
            assert!(of(wrong).is_err(), "{wrong:?}");
        }
        let about = USAGE.split("--images").nth(1).unwrap();
        let about = about.split("--json").next().unwrap();
        for by in images::PAINTERS {
            let id = by.maker.id;
            assert_eq!(of(&["-p", "x", "--images", id]).unwrap().images, Some(by));
            assert!(about.contains(id), "{about}");
        }
    }

    #[test]
    fn cp12_headless_run_does_not_take_the_prompt_or_the_limit_that_was_named() {
        let args = of(&["-p", "- 목록", "--max-cost", "0.25", "--timeout", "10m"]).unwrap();
        assert_eq!(args.prompt.as_deref(), Some("- 목록"));
        assert_eq!(args.max_cost, Some(250_000));
        assert_eq!(args.timeout, Some(Duration::from_secs(600)));
        assert_eq!(of(&["-p"]).unwrap().prompt, None);
        assert_eq!(of(&["-p", "-", "--json"]).unwrap().prompt, None);
        assert_eq!(
            of(&["--json", "-p", "x"]).unwrap().prompt.as_deref(),
            Some("x")
        );
        assert_eq!(of(&["-p", "--continue"]).unwrap().session, Which::Last);
        for wrong in [
            &["x"][..],
            &["-p", "x", "y"],
            &["-p", "x", "--yes"],
            &["-p", "x", "--model"],
            &["-p", "x", "--continue", "--resume", "1"],
            &["-p", "x", "--timeout", "0"],
            &["-p", "x", "--timeout", "1d"],
            &["-p", "x", "--max-cost", "-1"],
            &["-p", "x", "--max-cost", "nan"],
            &["-p", "x", "--effort", "full"],
            &["-p", "x", "--at", "24:00"],
            &["-p", "x", "--launchd"],
            &["-p", "x", "--out", "."],
        ] {
            assert!(of(wrong).is_err(), "{wrong:?}");
        }
        let scheduled = of(&["-p", "x", "--every", "30m", "--systemd", "--continue"]).unwrap();
        assert_eq!(scheduled.carried, ["--timeout", "3600s", "--continue"]);
        // What is carried reads back as the same options.
        let all = [
            "-p",
            "x",
            "--model",
            "m",
            "--effort",
            "xhigh",
            "--timeout",
            "2h",
            "--max-cost",
            "1.000001",
            "--web-search",
            "--images",
            "openai",
            "--resume",
            "7f",
            "--json",
        ];
        let first = of(&all).unwrap();
        let mut again = vec!["-p".to_owned(), "x".to_owned()];
        again.extend(first.carried.clone());
        let again: Vec<&str> = again.iter().map(String::as_str).collect();
        assert_eq!(of(&again).unwrap(), first);
    }
}
