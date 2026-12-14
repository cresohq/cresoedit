//! A temporary checkout. Worktrees share Git metadata and are not security sandboxes.
use creso_extension_api::{
    session::{self, Context, Incoming, Reply, Service},
    targets::{CAPABILITY, Phase, Prepare, Prepared, Status},
};
use serde_json::Value;
use std::process::Command;

fn git(dir: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

struct Checkout {
    root: String,
    path: String,
    branch: String,
}

impl Checkout {
    fn create(p: Prepare) -> Result<Self, String> {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_nanos();
        let name = format!("creso-{}-{nonce}", std::process::id());
        let path = std::env::temp_dir()
            .join(&name)
            .to_string_lossy()
            .into_owned();
        git(
            &p.repository,
            &["worktree", "add", "--detach", "--", &path, &p.base],
        )?;
        Ok(Self {
            root: p.repository,
            path,
            branch: name,
        })
    }
    fn snapshot(&self) -> Result<(), String> {
        git(&self.path, &["add", "-A"])?;
        let tree = git(&self.path, &["write-tree"])?;
        let head = git(&self.path, &["rev-parse", "HEAD"])?;
        let tip = if tree == git(&self.path, &["show", "-s", "--format=%T", "HEAD"])? {
            head
        } else {
            git(
                &self.path,
                &[
                    "commit-tree",
                    &tree,
                    "-p",
                    &head,
                    "-m",
                    "Agent worktree snapshot",
                ],
            )?
        };
        git(
            &self.root,
            &["update-ref", &format!("refs/heads/{}", self.branch), &tip],
        )?;
        Ok(())
    }
}
impl Drop for Checkout {
    fn drop(&mut self) {
        let _ = git(
            &self.root,
            &["worktree", "remove", "--force", "--", &self.path],
        );
        let _ = git(
            &self.root,
            &["update-ref", "-d", &format!("refs/heads/{}", self.branch)],
        );
    }
}
struct Worktree(Option<Checkout>);
impl Worktree {
    fn request(&mut self, cx: &mut Context<'_>, req: Incoming) -> Result<Value, String> {
        match req.method.as_str() {
            "prepare" => {
                let p = serde_json::from_value(req.params).map_err(|e| e.to_string())?;
                cx.progress("Creating worktree", None, false)
                    .map_err(|e| e.to_string())?;
                let checkout = Checkout::create(p)?;
                let result = Prepared {
                    location: checkout.path.clone(),
                    url: checkout.path.clone(),
                    branch: checkout.branch.clone(),
                };
                self.0 = Some(checkout);
                serde_json::to_value(result).map_err(|e| e.to_string())
            }
            "status" => {
                let ready = if let Some(c) = &self.0
                    && std::path::Path::new(&c.path).is_dir()
                {
                    if req.params.get("review") == Some(&Value::Bool(true)) {
                        c.snapshot()?;
                    }
                    true
                } else {
                    false
                };
                serde_json::to_value(Status {
                    state: if ready { Phase::Ready } else { Phase::Lost },
                    message: String::new(),
                })
                .map_err(|e| e.to_string())
            }
            "teardown" => {
                self.0 = None;
                Ok(Value::Null)
            }
            _ => Err("Unknown target method".into()),
        }
    }
}
impl Service for Worktree {
    fn call(&mut self, cx: &mut Context<'_>, req: Incoming) -> Reply {
        self.request(cx, req)
            .map_or_else(Reply::Error, Reply::Value)
    }
}
fn main() -> std::io::Result<()> {
    session::serve(&[CAPABILITY], Worktree(None))
}
