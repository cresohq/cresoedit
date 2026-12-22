//! GitHub Stars: the star count of the open project's GitHub repository in the status bar.
//!
//! The repository is found from the project's Git remotes the way `gh` picks it, locally or
//! over SSH for remote projects. The count comes from one `gh api` call and is refreshed every
//! ten minutes while the status item is visible. The editor starts this program only while the
//! item is shown and stops it when the item is hidden.

mod badge;
mod cache;
mod fetch;
mod remote;
mod run;
mod stars;
mod tracker;

use creso_extension_api::session::{self, Context, Incoming, Notifier, Reply, Service};
use creso_extension_api::ui::{self, Activation, EventBatch, RenderParams, method};
use serde_json::Value;

use crate::fetch::Tools;
use crate::stars::Stars;

#[derive(Default)]
struct Extension {
    stars: Stars,
}

impl Service for Extension {
    fn start(&mut self, _purpose: &str, _capabilities: &[String], notifier: Notifier) {
        self.stars
            .start(Tools::from_path(), cache::default_path(), move || {
                notifier.refresh(stars::VIEW);
            });
    }

    fn call(&mut self, _context: &mut Context<'_>, request: Incoming) -> Reply {
        match request.method.as_str() {
            method::EVENTS => match serde_json::from_value::<EventBatch>(request.params) {
                Ok(batch) => {
                    self.stars.apply(batch.events);
                    Reply::Value(Value::Null)
                }
                Err(error) => Reply::Error(error.to_string()),
            },
            method::RENDER => match serde_json::from_value::<RenderParams>(request.params) {
                Ok(params) if params.view == stars::VIEW => to_reply(&self.stars.render()),
                Ok(params) => Reply::Error(format!("Unknown view {}", params.view)),
                Err(error) => Reply::Error(error.to_string()),
            },
            method::ACTIVATE => {
                let mut activation = Activation::new();
                activation.message = self.stars.describe();
                to_reply(&activation)
            }
            other => Reply::Error(format!("Unknown method {other}")),
        }
    }
}

fn to_reply(value: &impl serde::Serialize) -> Reply {
    serde_json::to_value(value).map_or_else(|error| Reply::Error(error.to_string()), Reply::Value)
}

fn main() -> std::io::Result<()> {
    session::serve(&[ui::CAPABILITY], Extension::default())
}
