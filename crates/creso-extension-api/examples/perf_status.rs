//! A changing label makes each completed refresh observable in the render harness.
use creso_extension_api::{
    session::{self, Context, Incoming, Reply, Service},
    ui,
};
use serde_json::Value;

struct Counter(u64);

impl Service for Counter {
    fn call(&mut self, _: &mut Context<'_>, request: Incoming) -> Reply {
        if request.method != ui::method::RENDER {
            return Reply::Value(Value::Null);
        }
        self.0 += 1;
        Reply::Value(serde_json::json!(ui::ViewModel::Status {
            label: self.0.to_string(),
            tooltip: None,
        }))
    }
}

fn main() -> std::io::Result<()> {
    session::serve(&[ui::CAPABILITY], Counter(0))
}
