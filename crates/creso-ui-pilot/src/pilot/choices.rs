//! Base branch choices for the Pilot settings.

use creso_git::BranchInfo;

/// Remote whose branches can be the base branch (`origin/<base>` is what the Pilot fetches).
const BASE_REMOTE: &str = "origin/";

/// Branch names usable as the base branch: local branches and `origin/*` branches (without the
/// prefix), most recent first, without duplicates, `HEAD`, or the Pilot's own issue branches.
pub(crate) fn base_branch_choices(branches: &[BranchInfo]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for branch in branches {
        let name = if branch.is_remote {
            match branch.name.strip_prefix(BASE_REMOTE) {
                Some(name) => name,
                None => continue,
            }
        } else {
            branch.name.as_str()
        };
        if name.is_empty() || name == "HEAD" || name.starts_with("pilot/") {
            continue;
        }
        if !out.iter().any(|known| known == name) {
            out.push(name.to_owned());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use creso_git::BranchInfo;

    use super::base_branch_choices;

    fn branch(name: &str, is_remote: bool) -> BranchInfo {
        BranchInfo {
            name: name.to_owned(),
            is_current: false,
            is_remote,
            upstream: None,
            upstream_gone: false,
            ahead: 0,
            behind: 0,
            last_commit_subject: String::new(),
        }
    }

    #[test]
    fn base_branches_merge_local_and_origin() {
        let branches = [
            branch("develop", false),
            branch("pilot/3-fix", false),
            branch("origin/HEAD", true),
            branch("origin/develop", true),
            branch("origin/main", true),
            branch("upstream/other", true),
        ];
        assert_eq!(base_branch_choices(&branches), ["develop", "main"]);
    }
}
