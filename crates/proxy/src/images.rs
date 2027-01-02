//! `POST /image`: the sandbox asks for one new image (ADR 0026).
//!
//! `piecrust_policy::images` decides, and writes the request that goes to the image API with the
//! real key. The switch and the list are the owner's ([`Pictures`]), as for a web search. The image
//! comes back as it is, in base64 and JSON. Nothing here decodes it, and no file is written.

use http_body_util::{BodyExt, Limited};
use hyper::Request;
use hyper::body::Incoming;
use piecrust_policy::cost::End;
use piecrust_policy::host_command::answer;
use piecrust_policy::images::{self, Description, Image, Made, Pictured};
use piecrust_policy::switched::Stop;
use tokio::time::timeout;

use crate::switched::{KeepList, Leaving, Switch, body, json, not_sent};
use crate::{Answer, Shared};

/// The one request target.
pub(crate) const TARGET: &str = "/image";

/// Writes down every image of the session.
pub type KeepPictures = KeepList<Pictured>;

/// The images of a session.
pub type Pictures = Switch<Pictured>;

impl Pictures {
    /// Whether the session only plans from now on. Then no image is made.
    pub fn plan(&self, plans: bool) {
        self.now().plan(plans);
    }
}

pub(crate) async fn ask(shared: &Shared, request: Request<Incoming>) -> Result<Answer, Answer> {
    let description = match body(shared, request, images::MAX_BODY).await? {
        Some(body) => Description::parse(&body),
        None => Err(Stop::TooLong.into()),
    };
    let made = match description {
        Ok(description) => run(shared, description).await,
        Err(refused) => Err(not_sent(refused)),
    };
    Ok(json(match made {
        Ok((Image { kind, data }, cost)) => {
            let cost = cost.map_or_else(|| "null".to_owned(), |cost| cost.to_string());
            // All of it is base64, a number and a word of the policy.
            format!(r#"{{"failed":false,"kind":"{kind}","cost":{cost},"data":"{data}"}}"#)
        }
        Err(text) => answer(true, &text),
    }))
}

/// The image and what it has cost, or what the agent hears.
async fn run(shared: &Shared, description: Description) -> Result<(Image, Option<u64>), String> {
    let list = &shared.images;
    let Leaving {
        by,
        _turn,
        mut open,
        request,
    } = list.ready(shared, &description).await?;
    let answering = async {
        let (head, body, _connection) = request.send(&mut open).await.ok()?;
        list.now().answered();
        if !head.status.is_success() {
            return Some(images::refused(by, head.status.as_u16()));
        }
        let body = Limited::new(body, shared.limits.image_answer).collect();
        Some(images::read(by, &body.await.ok()?.to_bytes()))
    };
    let made = timeout(shared.limits.image_time, answering).await;
    // It may be finished and paid for. Nothing sends it again.
    let made = made.ok().flatten().unwrap_or_else(|| Made {
        image: Err("its answer did not come whole and in time".to_owned()),
        end: End::Unsaid,
    });
    let cost = by.cost(&made.end);
    let paid = if cost == Some(0) {
        ""
    } else {
        " It may have been paid for."
    };
    open.costs(made.end);
    list.now().costs(cost);
    // There is nothing to refuse any more if this fails.
    list.saved().await;
    let image = made.image;
    let image = image
        .map_err(|why| format!("The description was sent, and there is no image: {why}.{paid}"));
    Ok((image?, cost))
}
