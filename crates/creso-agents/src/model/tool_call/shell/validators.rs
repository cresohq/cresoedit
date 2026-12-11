use std::path::{Component, Path};

use super::{dash_flag_matches, flag_matches, is_external_path_arg, short_flags_contain};

/// Blocks `printf -v` variable assignment forms (including attached `-vVAR` and bundled short flags
/// before `--`).
pub(super) fn is_safe_printf_args(args: &[String]) -> bool {
    for arg in args {
        if arg == "--" {
            break;
        }
        if short_flags_contain(arg, 'v', "") {
            return false;
        }
    }
    true
}

/// Restricts `cd` to a single relative downward directory path inside the workspace.
///
/// Rejects empty `cd` (`$HOME`), `cd -` (`OLDPWD`), option flags (`-P`, `-L`, etc.), absolute
/// paths, `~` home prefixes, and `..` parent traversal segments.
pub(super) fn is_safe_cd_args(args: &[String]) -> bool {
    let [target] = args else {
        return false;
    };
    if target.is_empty()
        || target.starts_with('-')
        || target.starts_with('~')
        || target.contains('\\')
    {
        return false;
    }

    let mut has_component = false;
    let mut saw_first_normal = false;
    for component in Path::new(target).components() {
        has_component = true;
        match component {
            Component::CurDir => {}
            Component::Normal(segment) => {
                if !saw_first_normal {
                    saw_first_normal = true;
                    if segment.to_string_lossy().starts_with('~') {
                        return false;
                    }
                }
            }
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return false,
        }
    }
    has_component
}

/// Blocks ripgrep preprocessor flags that execute external commands.
pub(super) fn is_safe_rg_args(args: &[String]) -> bool {
    !args
        .iter()
        .any(|arg| flag_matches(arg, "--pre") || flag_matches(arg, "--pre-glob"))
}

/// Blocks `find` actions that delete files, execute commands, or write files.
pub(super) fn is_safe_find_args(args: &[String]) -> bool {
    const FORBIDDEN: &[&str] = &[
        "-delete", "-exec", "-execdir", "-ok", "-okdir", "-fprint", "-fprint0", "-fprintf", "-fls",
    ];
    !args
        .iter()
        .any(|arg| FORBIDDEN.iter().any(|flag| flag_matches(arg, flag)))
}

/// Blocks `fd` command-execution flags (`-x`, `-X`, `--exec`, `--exec-batch`).
pub(super) fn is_safe_fd_args(args: &[String]) -> bool {
    !args.iter().any(|arg| {
        flag_matches(arg, "--exec")
            || flag_matches(arg, "--exec-batch")
            || short_flags_contain(arg, 'x', "deEtcSj")
            || short_flags_contain(arg, 'X', "deEtcSj")
    })
}

/// Blocks `tree` file-output flags (`-o`, `--output`).
pub(super) fn is_safe_tree_args(args: &[String]) -> bool {
    !args
        .iter()
        .any(|arg| flag_matches(arg, "--output") || short_flags_contain(arg, 'o', "LPITtH"))
}

/// Blocks `sort` file-output, external-compressor, and GNU abbreviated long-option bypasses by
/// rejecting `-o` and allowlisting exact safe long options.
pub(super) fn is_safe_sort_args(args: &[String]) -> bool {
    const SAFE_LONG_OPTIONS: &[&str] = &[
        "--ignore-leading-blanks",
        "--dictionary-order",
        "--ignore-case",
        "--general-numeric-sort",
        "--ignore-nonprinting",
        "--month-sort",
        "--human-numeric-sort",
        "--numeric-sort",
        "--random-sort",
        "--reverse",
        "--sort",
        "--unique",
        "--version-sort",
        "--zero-terminated",
        "--check",
        "--stable",
        "--key",
        "--field-separator",
        "--merge",
        "--debug",
    ];

    for arg in args {
        if arg == "--" {
            break;
        }
        if arg.starts_with("--") {
            let opt_name = arg.split_once('=').map_or(arg.as_str(), |(name, _)| name);
            if !SAFE_LONG_OPTIONS.contains(&opt_name) {
                return false;
            }
            continue;
        }
        if short_flags_contain(arg, 'o', "kStT") {
            return false;
        }
    }
    true
}

/// Blocks `uniq` from writing to a second positional `OUTPUT` file argument.
pub(super) fn is_safe_uniq_args(args: &[String]) -> bool {
    let mut positional = 0usize;
    let mut skip_next = false;
    let mut after_double_dash = false;
    for arg in args {
        if skip_next {
            skip_next = false;
            continue;
        }
        if !after_double_dash {
            if arg == "--" {
                after_double_dash = true;
                continue;
            }
            if matches!(
                arg.as_str(),
                "-f" | "-s" | "-w" | "--skip-fields" | "--skip-chars" | "--check-chars"
            ) {
                skip_next = true;
                continue;
            }
            if arg.starts_with('-') && arg != "-" {
                continue;
            }
        }
        positional += 1;
        if positional > 1 {
            return false;
        }
    }
    true
}

/// Allows read-only `git` subcommands with no leading global flags (such as `-c` or
/// `--exec-path`) and no file-writing or branch-mutating flags.
pub(super) fn is_safe_git_args(args: &[String]) -> bool {
    let Some((subcmd, rest)) = args.split_first() else {
        return false;
    };
    if !matches!(
        subcmd.as_str(),
        "status" | "diff" | "log" | "show" | "branch" | "rev-parse" | "ls-files"
    ) {
        return false;
    }
    if rest.iter().any(|arg| {
        flag_matches(arg, "--output")
            || flag_matches(arg, "--ext-diff")
            || flag_matches(arg, "--textconv")
    }) {
        return false;
    }
    if subcmd == "branch" {
        return is_safe_git_branch_args(rest);
    }
    true
}

/// Keeps `git branch` strictly read-only by blocking branch creation, renaming, and deletion.
///
/// Optional-argument flags (`--color`, `--column`, `--abbrev`) use `PARSE_OPT_OPTARG` and never
/// consume a space-separated value, so they are intentionally excluded from `VALUE_LONG`.
fn is_safe_git_branch_args(args: &[String]) -> bool {
    const FORBIDDEN_LONG: &[&str] = &[
        "--delete",
        "--move",
        "--copy",
        "--force",
        "--edit-description",
        "--set-upstream-to",
        "--unset-upstream",
        "--track",
        "--no-track",
        "--create-reflog",
    ];
    const VALUE_LONG: &[&str] = &[
        "--merged",
        "--no-merged",
        "--contains",
        "--no-contains",
        "--points-at",
        "--format",
        "--sort",
    ];

    let mut allow_positional = false;
    let mut skip_next = false;
    let mut after_double_dash = false;
    for arg in args {
        if skip_next {
            skip_next = false;
            continue;
        }
        if !after_double_dash {
            if arg == "--" {
                after_double_dash = true;
                continue;
            }
            if FORBIDDEN_LONG.iter().any(|flag| flag_matches(arg, flag)) {
                return false;
            }
            if ['d', 'D', 'm', 'M', 'c', 'C', 'f', 'u', 'l']
                .iter()
                .any(|flag| short_flags_contain(arg, *flag, ""))
            {
                return false;
            }
            if flag_matches(arg, "--list") {
                allow_positional = true;
                continue;
            }
            if VALUE_LONG.contains(&arg.as_str()) {
                skip_next = true;
                continue;
            }
            if arg.starts_with('-') {
                continue;
            }
        }
        if !allow_positional {
            return false;
        }
    }
    true
}

/// Allows standard local `cargo` check/test/build subcommands without config, target-path, or
/// unstable-flag overrides.
pub(super) fn is_safe_cargo_args(args: &[String]) -> bool {
    const FORBIDDEN_LONG: &[&str] = &[
        "--manifest-path",
        "--target-dir",
        "--artifact-dir",
        "--out-dir",
        "--config",
        "--config-path",
    ];

    let Some((subcmd, rest)) = args.split_first() else {
        return false;
    };
    if !matches!(
        subcmd.as_str(),
        "check" | "test" | "clippy" | "fmt" | "build" | "doc" | "metadata" | "tree"
    ) {
        return false;
    }
    !rest.iter().any(|arg| {
        FORBIDDEN_LONG.iter().any(|flag| flag_matches(arg, flag))
            || short_flags_contain(arg, 'Z', "pF")
    })
}

/// Allows standard package-manager test/check/build subcommands (excluding arbitrary `run`,
/// config/shell/directory overrides, and out-of-workspace `-w`/`--workspace` targets).
pub(super) fn is_safe_js_pkg_args(args: &[String]) -> bool {
    const FORBIDDEN_LONG: &[&str] = &[
        "--script-shell",
        "--userconfig",
        "--globalconfig",
        "--config",
        "--prefix",
        "--dir",
        "--cwd",
        "--registry",
        "--cache",
        "--store-dir",
    ];

    let Some((subcmd, rest)) = args.split_first() else {
        return false;
    };
    if !matches!(
        subcmd.as_str(),
        "test" | "lint" | "typecheck" | "check" | "build"
    ) {
        return false;
    }

    let mut check_workspace_next = false;
    for arg in rest {
        if check_workspace_next {
            check_workspace_next = false;
            if is_external_path_arg(arg) {
                return false;
            }
            continue;
        }
        if FORBIDDEN_LONG.iter().any(|flag| flag_matches(arg, flag))
            || arg.starts_with("--config.")
            || short_flags_contain(arg, 'C', "")
        {
            return false;
        }
        if arg == "-w" || arg == "--workspace" {
            check_workspace_next = true;
            continue;
        }
        if let Some(val) = arg.strip_prefix("--workspace=")
            && is_external_path_arg(val)
        {
            return false;
        }
        if let Some(val) = arg.strip_prefix("-w")
            && !val.is_empty()
        {
            let target = val.strip_prefix('=').unwrap_or(val);
            if is_external_path_arg(target) {
                return false;
            }
        }
    }
    true
}

/// Allows local `go` check/test/build subcommands without output-file, profile-write,
/// exec-wrapper, or workspace-escape flags.
pub(super) fn is_safe_go_args(args: &[String]) -> bool {
    const FORBIDDEN: &[&str] = &[
        "o",
        "exec",
        "toolexec",
        "vettool",
        "coverprofile",
        "cpuprofile",
        "memprofile",
        "blockprofile",
        "mutexprofile",
        "trace",
        "outputdir",
        "C",
        "overlay",
        "modfile",
    ];

    let Some((subcmd, rest)) = args.split_first() else {
        return false;
    };
    if !matches!(subcmd.as_str(), "test" | "vet" | "build" | "list") {
        return false;
    }
    !rest.iter().any(|arg| {
        FORBIDDEN.iter().any(|name| {
            dash_flag_matches(arg, name)
                || arg
                    .strip_prefix("--test.")
                    .or_else(|| arg.strip_prefix("-test."))
                    .is_some_and(|tail| {
                        let flag_name = tail.split_once('=').map_or(tail, |(flag, _)| flag);
                        flag_name == *name
                    })
        })
    })
}

/// Blocks `pytest` flags that write arbitrary files, load external configs/plugins, or target
/// paths outside the workspace.
pub(super) fn is_safe_pytest_args(args: &[String]) -> bool {
    const FORBIDDEN_LONG: &[&str] = &[
        "--log-file",
        "--junitxml",
        "--junit-xml",
        "--result-log",
        "--basetemp",
        "--config-file",
        "--rootdir",
        "--override-ini",
        "--confcutdir",
    ];

    let mut after_double_dash = false;
    for arg in args {
        if !after_double_dash {
            if arg == "--" {
                after_double_dash = true;
                continue;
            }
            if FORBIDDEN_LONG.iter().any(|flag| flag_matches(arg, flag))
                || short_flags_contain(arg, 'c', "kmrW")
                || short_flags_contain(arg, 'o', "kmrW")
                || short_flags_contain(arg, 'p', "kmrW")
            {
                return false;
            }
            if arg.starts_with('-') {
                continue;
            }
        }
        if is_external_path_arg(arg) {
            return false;
        }
    }
    true
}

/// Blocks `vitest` / `jest` flags that load arbitrary configs/hooks, write arbitrary output files,
/// or target test paths outside the workspace.
pub(super) fn is_safe_js_test_args(args: &[String]) -> bool {
    const FORBIDDEN_LONG: &[&str] = &[
        "--config",
        "--setupFiles",
        "--setup-files",
        "--setupFilesAfterEnv",
        "--setup-files-after-env",
        "--globalSetup",
        "--global-setup",
        "--globalTeardown",
        "--global-teardown",
        "--coverageDirectory",
        "--coverage-directory",
        "--root",
        "--dir",
        "--outputFile",
        "--output-file",
        "--resolver",
        "--runner",
        "--testEnvironment",
        "--test-environment",
        "--transform",
        "--preset",
    ];

    let mut after_double_dash = false;
    for arg in args {
        if !after_double_dash {
            if arg == "--" {
                after_double_dash = true;
                continue;
            }
            if FORBIDDEN_LONG.iter().any(|flag| flag_matches(arg, flag))
                || short_flags_contain(arg, 'c', "tw")
                || short_flags_contain(arg, 'r', "tw")
            {
                return false;
            }
            if arg.starts_with('-') {
                continue;
            }
        }
        if is_external_path_arg(arg) {
            return false;
        }
    }
    true
}
