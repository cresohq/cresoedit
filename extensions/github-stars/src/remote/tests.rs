use super::{GithubRepo, parse_remote_url, select_repository};

fn repo(owner: &str, name: &str) -> GithubRepo {
    GithubRepo {
        owner: owner.to_owned(),
        name: name.to_owned(),
    }
}

#[test]
fn recognizes_https_and_ssh_remotes() {
    let expected = Some(repo("cresohq", "cresoedit"));
    for url in [
        "https://github.com/cresohq/cresoedit",
        "https://github.com/cresohq/cresoedit.git",
        "https://github.com/cresohq/cresoedit/",
        "http://www.github.com/cresohq/cresoedit.git",
        "https://user:token@github.com/cresohq/cresoedit.git",
        "git@github.com:cresohq/cresoedit.git",
        "git@github.com:cresohq/cresoedit",
        "GitHub.com:cresohq/cresoedit.git",
        "ssh://git@github.com/cresohq/cresoedit.git",
        "ssh://git@github.com:22/cresohq/cresoedit.git",
        "ssh://git@ssh.github.com:443/cresohq/cresoedit.git",
        "git://github.com/cresohq/cresoedit.git",
        "  git@github.com:cresohq/cresoedit.git\n",
    ] {
        assert_eq!(parse_remote_url(url), expected, "{url}");
    }
    assert_eq!(
        parse_remote_url("git@github.com:my-org/my.repo_name.git"),
        Some(repo("my-org", "my.repo_name"))
    );
}

#[test]
fn rejects_other_hosts_and_malformed_remotes() {
    for url in [
        "https://gitlab.com/cresohq/cresoedit.git",
        "git@bitbucket.org:cresohq/cresoedit.git",
        "https://github.com.evil.example/cresohq/cresoedit",
        "https://github.com/cresohq",
        "https://github.com/",
        "git@github.com:cresohq/../x",
        "file:///home/me/github.com/cresohq/cresoedit",
        "/srv/git/github.com:cresohq/cresoedit",
        "../cresoedit",
        "",
    ] {
        assert_eq!(parse_remote_url(url), None, "{url}");
    }
}

#[test]
fn selects_remotes_like_gh() {
    let settings = "remote.origin.url git@github.com:me/fork.git\n\
                    remote.upstream.url https://github.com/cresohq/cresoedit.git\n";
    assert_eq!(
        select_repository(settings),
        Some(repo("cresohq", "cresoedit"))
    );
    let github_over_origin = "remote.origin.url https://github.com/me/a\n\
                              remote.github.url https://github.com/me/b\n";
    assert_eq!(select_repository(github_over_origin), Some(repo("me", "b")));
    // A non-GitHub `upstream` does not count; other names come alphabetically.
    let mixed = "remote.upstream.url https://gitlab.com/x/y\n\
                 remote.zeta.url https://github.com/z/z\n\
                 remote.alpha.url https://github.com/a/a\n";
    assert_eq!(select_repository(mixed), Some(repo("a", "a")));
    assert_eq!(select_repository(""), None);
    assert_eq!(
        select_repository("remote.origin.url https://gitlab.com/x/y\n"),
        None
    );
}

#[test]
fn the_gh_default_repository_wins() {
    let base = "remote.origin.url git@github.com:me/fork.git\n\
                remote.origin.gh-resolved base\n\
                remote.upstream.url https://github.com/cresohq/cresoedit.git\n";
    assert_eq!(select_repository(base), Some(repo("me", "fork")));
    let parent = "remote.origin.url git@github.com:me/fork.git\n\
                  remote.origin.gh-resolved cresohq/cresoedit\n";
    assert_eq!(
        select_repository(parent),
        Some(repo("cresohq", "cresoedit"))
    );
    let dotted = "remote.my.fork.url git@github.com:me/fork.git\n";
    assert_eq!(select_repository(dotted), Some(repo("me", "fork")));
}
