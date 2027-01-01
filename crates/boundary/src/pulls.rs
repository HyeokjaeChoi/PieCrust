//! Pull requests and their CI for the user ([ADR 0023]). A branch counts only if the journal of
//! the approvals says that this session has pushed it, and nothing inside writes there.
//!
//! [ADR 0023]: https://github.com/HyeokjaeChoi/PieCrust/blob/main/docs/adr/0023-pull-requests.md

use piecrust_core::Text;
use piecrust_policy::pull::{
    self as rules, Head, Listed, MAX_FAILED, OTHER_APPS, Standing, TOKEN_PAGE, tally,
};
use piecrust_protocol::pull::{
    Actions, Checks, Form, Job, Mark, Opening, Pull, PullAsk, PullFound, Run, Status, Statuses,
    Trouble, Wanted,
};
use piecrust_proxy::{Looked, Opening as Opened, PullForm, WantedPull};
use tokio::sync::oneshot;

use crate::approvals::{Approvals, Unasked};
use crate::environment::Surroundings;

impl Surroundings {
    /// What the user does about a pull request. **Only for what they have pressed**, or for a
    /// screen with CI that they can see.
    pub async fn pull(&self, approvals: &Approvals, asked: &PullAsk) -> PullFound {
        match asked {
            PullAsk::Form { repository, branch } => {
                let head = match self.head(approvals, repository, branch).await {
                    Ok(head) => head,
                    Err(why) => return PullFound::Form(Err(why)),
                };
                let form = self.pulls.form(&head).await;
                let form = form.map(|form| Box::new(shown(&head, form)));
                PullFound::Form(form.map_err(|why| trouble(&head, &why)))
            }
            PullAsk::Open(wanted) => PullFound::Open(self.open(wanted).await),
            PullAsk::Checks {
                repository,
                branch,
                pressed,
            } => {
                let head = match self.head(approvals, repository, branch).await {
                    Ok(head) => head,
                    Err(why) => return PullFound::Checks(Err(why)),
                };
                let looked = self.pulls.checks(&head, *pressed).await;
                PullFound::Checks(checks(&head, looked).map(Box::new))
            }
            PullAsk::Log {
                repository,
                branch,
                job,
            } => {
                let head = match self.head(approvals, repository, branch).await {
                    Ok(head) => head,
                    Err(why) => return PullFound::Log(Err(why)),
                };
                let log = self.pulls.log(&head, *job).await;
                PullFound::Log(log.map_err(|why| trouble(&head, &why)))
            }
        }
    }

    /// The last push of the session to this branch that GitHub has carried out.
    async fn head(
        &self,
        approvals: &Approvals,
        repository: &Text,
        branch: &Text,
    ) -> Result<Head, Trouble> {
        let pushes = approvals.finished_pushes().await;
        let pushes = pushes.map_err(|why| sentence(&why))?;
        let push = pushes.iter().find(|push| {
            push.repository().to_string() == repository.as_str()
                && push.branch().as_str() == branch.as_str()
        });
        let push = push.ok_or_else(|| sentence("이 세션이 push한 브랜치가 아닙니다"))?;
        let policy = self.policy().map_err(|why| sentence(&why))?;
        Head::new(&policy, push).ok_or_else(|| sentence("정책에 이 저장소가 없습니다"))
    }

    async fn open(&self, wanted: &Wanted) -> Opening {
        let head = self.pulls.head(&wanted.form);
        let lines = self.lines.clone();
        let before = async move |line| {
            let (kept, is_kept) = oneshot::channel();
            lines.send(Unasked { line, kept }).await.is_ok() && is_kept.await.is_ok()
        };
        let Wanted {
            form,
            base,
            title,
            body,
            draft,
        } = wanted.clone();
        let wanted = WantedPull {
            form,
            base,
            title,
            body,
            draft,
        };
        let opened = self.pulls.open(wanted, before).await;
        let about = |why: &rules::Trouble| match &head {
            Some(head) => trouble(head, why),
            None => sentence(&why.to_string()),
        };
        match (opened, &head) {
            (Opened::NotSent(why), _) => Opening::NotSent(about(&why)),
            (Opened::Wrong(why), _) => Opening::NotSent(sentence(&why)),
            (Opened::Refused(why), _) => Opening::Refused(about(&why)),
            (Opened::Changed(form), Some(head)) => Opening::Changed(Box::new(shown(head, *form))),
            (Opened::Opened { pull, moved }, Some(head)) => Opening::Opened {
                pull: open_pull(head, &pull),
                moved,
            },
            (_, head) => Opening::Unknown {
                page: head.as_ref().map(Head::pulls_page),
            },
        }
    }
}

fn sentence(why: &str) -> Trouble {
    Trouble {
        why: Text::new(why),
        token_page: None,
        pull_page: None,
        until: None,
    }
}

fn trouble(head: &Head, why: &rules::Trouble) -> Trouble {
    Trouble {
        why: Text::new(&why.to_string()),
        token_page: why.is_about_the_token().then(|| TOKEN_PAGE.to_owned()),
        pull_page: Some(head.new_page()),
        until: match why {
            rules::Trouble::Limited(until) => Some(*until),
            _ => None,
        },
    }
}

/// Where the session has pushed the branch, if it is somewhere else now.
fn pushed(head: &Head, commit: &impl ToString) -> Option<Text> {
    let pushed = head.pushed().to_string();
    (pushed != commit.to_string()).then(|| Text::new(&pushed))
}

fn shown(head: &Head, form: PullForm) -> Form {
    let base = form.about.default_branch;
    Form {
        id: form.id,
        repository: Text::new(&head.repository().to_string()),
        branch: Text::new(head.branch().as_str()),
        base: Text::new(base.as_ref().map_or("", |base| base.as_str())),
        public: form.about.public,
        commit: Text::new(&form.commit.to_string()),
        pushed: pushed(head, &form.commit),
        open: form.open.map(|pull| open_pull(head, &pull)),
    }
}

fn open_pull(head: &Head, pull: &rules::Pull) -> Pull {
    Pull {
        number: pull.number,
        title: Text::new(&pull.title),
        base: Text::new(&pull.base),
        draft: pull.draft,
        page: head.pull_page(pull),
    }
}

fn standing(standing: Standing) -> (Text, Mark) {
    let mark = match standing {
        Standing::Passed => Mark::Good,
        Standing::Failed => Mark::Bad,
        _ => Mark::Other,
    };
    (Text::new(&standing.to_string()), mark)
}

fn checks(head: &Head, looked: Looked) -> Result<Checks, Trouble> {
    let about = |why: rules::Trouble| trouble(head, &why);
    let read = looked.checks.map_err(about)?;
    let mut failed: Vec<_> = read.failed;
    let actions = read.runs.map(|Listed { all, more }| {
        let counts = tally("GitHub Actions", all.iter().map(|run| run.standing), more);
        let red = all.iter().filter(|run| run.standing == Standing::Failed);
        let unread = red.count().saturating_sub(MAX_FAILED);
        let left_out = (unread > 0).then(|| {
            Text::new(&format!(
                "실패한 workflow {unread}개의 job은 읽지 않았습니다"
            ))
        });
        let runs = all.iter().enumerate().map(|(at, run)| {
            let jobs = failed.iter().position(|(of, _)| *of == at);
            let jobs = jobs.map_or_else(|| Ok(Vec::new()), |jobs| failed.swap_remove(jobs).1);
            let job = |job: rules::Job| Job {
                id: job.id,
                name: Text::new(&job.name),
                page: head.job_page(run, &job),
                step: job.step.map(|(_, name)| Text::new(&name)),
            };
            let jobs = jobs.map(|jobs| jobs.into_iter().map(job).collect());
            let (words, mark) = standing(run.standing);
            Run {
                name: Text::new(&run.name),
                standing: words,
                mark,
                page: head.run_page(run),
                failed: jobs.map_err(about),
            }
        });
        Actions {
            runs: runs.collect(),
            line: Text::new(&format!("{counts}. {OTHER_APPS}")),
            left_out,
        }
    });
    let statuses = read.statuses.map(|Listed { all, more }| Statuses {
        line: Text::new(&tally(
            "commit status",
            all.iter().map(|one| one.standing),
            more,
        )),
        all: all.into_iter().map(status).collect(),
    });
    let open = read
        .open
        .map(|pull| pull.map(|pull| open_pull(head, &pull)));
    Ok(Checks {
        commit: Text::new(&read.commit.to_string()),
        pushed: pushed(head, &read.commit),
        open: open.map_err(about),
        actions: actions.map_err(about),
        statuses: statuses.map_err(about),
        at: looked.at,
        paused: looked.paused,
        goes_on: looked.goes_on,
    })
}

fn status(status: rules::Status) -> Status {
    let (words, mark) = standing(status.standing);
    Status {
        name: Text::new(&status.name),
        standing: words,
        mark,
        about: Text::new(&status.about),
        link: status.link,
    }
}
