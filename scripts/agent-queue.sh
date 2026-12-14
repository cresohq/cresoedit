#!/usr/bin/env bash
# Overnight queue: works through GitHub issues labeled `agent:ready`, one at a time, each with a
# fresh Claude Code agent that follows AGENTS.md §7. Stand-in until the in-app Autopilot (#9).
#
#   caffeinate -i -s ./scripts/agent-queue.sh                    one PR per issue against main
#   caffeinate -i -s ./scripts/agent-queue.sh --branch night     all issues stack on branch `night`
#   ./scripts/agent-queue.sh --branch night --finish             open the PR night -> main
#   ./scripts/agent-queue.sh --once                              run one issue, then stop
#   ./scripts/agent-queue.sh --dry-run                           show the order, run nothing
#   caffeinate -i -s ./scripts/agent-queue.sh --workers 2        two issues at a time
#
# Workers (`--workers N`, one PR per issue only): up to N agents run at once, each on its own issue
# and with its own Cargo target folder (target/worker-1, target/worker-2, ...), because builds of
# different branches in one target folder block each other and overwrite each other's artifacts.
# Each worker folder is a full debug build (tens of GB), reused by later issues and pruned like
# target/. Merges stay one PR at a time; an agent whose PR conflicts rebases and checks again.
#
# Integration branch (`--branch NAME`, AGENTS.md §7.4): the branch is created from origin/main if it
# does not exist yet. Every issue is committed straight onto it (no PR per issue, no manual-test
# hand-over), and the agent appends what to test to HANDOFF.md on the branch. An issue that is done
# gets `agent:integrated` and stays open until the branch reaches main. `--finish` removes
# HANDOFF.md and opens one PR into main whose body is the hand-over (with `Closes #N` lines).
#
# Bash reads a running script from the file as it goes: while a queue runs, change this file only
# by replacing it (write a new file and `mv` it over), never by editing it in place.
#
# Platform: an issue labeled `platform:linux` (or `platform:macos`) must be implemented on that
# operating system, so the queue only picks it on a machine that runs it. Other machines skip it.
#
# Order: issues labeled `priority` first, then oldest first. An issue whose body says
# "Depends on #N" waits until #N is closed (its PR merged) or, with --branch, integrated on the
# branch. Logs: target/agent-queue/.
#
# Environment:
#   CRESO_QUEUE_CLAUDE   Claude Code binary (default: the one bundled with claude-agent-acp, else `claude`)
#   CRESO_QUEUE_MODEL    model (default: claude-opus-5-5)
#   CRESO_QUEUE_HOURS    time limit per issue in hours (default: 4)
set -uo pipefail

if [ -d "${HOME}/.cargo/bin" ]; then
    export PATH="${HOME}/.cargo/bin:${PATH}"
fi
cd "$(dirname "$0")/.."
root="$(pwd)"

repo="cresohq/cresoedit"
model="${CRESO_QUEUE_MODEL:-claude-opus-5-5}"
max_seconds=$(( ${CRESO_QUEUE_HOURS:-4} * 3600 ))
max_failures=3
limit_wait=1800
max_limit_retries=8
handoff_file="HANDOFF.md"

bundled="${HOME}/.npm-global/lib/node_modules/@agentclientprotocol/claude-agent-acp/node_modules/@anthropic-ai/claude-agent-sdk-darwin-arm64/claude"
if [ -n "${CRESO_QUEUE_CLAUDE:-}" ]; then
    claude_bin="${CRESO_QUEUE_CLAUDE}"
elif [ -x "${bundled}" ]; then
    claude_bin="${bundled}"
else
    claude_bin="$(command -v claude || true)"
fi

usage() {
    echo "Usage: $0 [--branch NAME [--finish]] [--workers N] [--once] [--dry-run]" >&2
    exit 2
}

once=0
dry_run=0
finish=0
branch=""
workers=1
while [ $# -gt 0 ]; do
    case "$1" in
        --once) once=1 ;;
        --dry-run) dry_run=1 ;;
        --finish) finish=1 ;;
        --branch)
            [ $# -ge 2 ] || usage
            branch="$2"
            shift
            ;;
        --branch=*) branch="${1#--branch=}" ;;
        --workers)
            [ $# -ge 2 ] || usage
            workers="$2"
            shift
            ;;
        --workers=*) workers="${1#--workers=}" ;;
        *) usage ;;
    esac
    shift
done
if [ "${finish}" -eq 1 ] && [ -z "${branch}" ]; then
    usage
fi
case "${workers}" in
    [1-4]) ;;
    *) echo "--workers must be between 1 and 4." >&2; exit 2 ;;
esac
if [ "${workers}" -gt 1 ] && [ -n "${branch}" ]; then
    echo "--workers works only without --branch: one integration branch takes one issue at a time." >&2
    exit 2
fi
if [ -n "${branch}" ]; then
    case "${branch}" in
        main | agent/*) echo "--branch must name an integration branch, not ${branch}." >&2; exit 2 ;;
    esac
    git check-ref-format --branch "${branch}" >/dev/null 2>&1 || { echo "Invalid branch name: ${branch}" >&2; exit 2; }
fi
slug="$(printf '%s' "${branch}" | tr -c 'A-Za-z0-9._-' '-')"
worktree="$(dirname "${root}")/cresoedit-wt-${slug}"

log_dir="${root}/target/agent-queue/$(date +%Y-%m-%d_%H%M)"
mkdir -p "${log_dir}"

say() {
    echo "[$(date +%H:%M:%S)] $*" | tee -a "${log_dir}/queue.log"
}

# The `platform:` label value of this machine (AGENTS.md §7.1).
case "$(uname -s)" in
    Linux) host_platform="linux" ;;
    Darwin) host_platform="macos" ;;
    *) host_platform="other" ;;
esac

# jq filter: true for an issue without `platform:` labels or with the label of this machine.
platform_match='([.labels[].name | select(startswith("platform:"))] | all(. == "platform:'"${host_platform}"'"))'

# Issue numbers in queue order: `priority` first, then oldest first. Issues for another platform
# are left out.
queue_order() {
    gh issue list -R "${repo}" --label agent:ready --state open --limit 100 \
        --json number,createdAt,labels \
        --jq "map(select(${platform_match})) | sort_by([([.labels[].name] | index(\"priority\") | not), .createdAt]) | .[].number"
}

# `agent:ready` issues that only another platform can work on.
other_platform_issues() {
    gh issue list -R "${repo}" --label agent:ready --state open --limit 100 \
        --json number,labels \
        --jq "map(select(${platform_match} | not)) | .[] | \"#\\(.number) (\\([.labels[].name | select(startswith(\"platform:\"))] | join(\",\")))\""
}

# True when the integration branch carries a commit with a `Closes #N` line that main does not have.
integrated_on_branch() {
    [ -n "${branch}" ] || return 1
    git -C "${root}" log --format=%B "origin/${branch}" ^origin/main 2>/dev/null \
        | grep -qiE "^(closes|fixes|resolves) #$1\$"
}

# Open issues that `issue` names as "Depends on #N" and that are neither closed nor integrated.
open_dependencies() {
    local dep
    for dep in $(gh issue view "$1" -R "${repo}" --json body --jq '.body' \
        | grep -oiE 'depends on #[0-9]+' | grep -oE '[0-9]+' | sort -u); do
        if integrated_on_branch "${dep}"; then
            continue
        fi
        if [ "$(gh issue view "${dep}" -R "${repo}" --json state --jq '.state' 2>/dev/null)" = "OPEN" ]; then
            printf '#%s ' "${dep}"
        fi
    done
}

# First issue in queue order whose dependencies are all met. Arguments: issues already running.
next_issue() {
    local issue waiting running=" $* "
    if [ -n "${branch}" ]; then
        git -C "${root}" fetch -q origin main "${branch}" 2>/dev/null
    fi
    for issue in $(queue_order); do
        if [[ "${running}" == *" ${issue} "* ]]; then
            continue
        fi
        waiting="$(open_dependencies "${issue}")"
        if [ -z "${waiting}" ]; then
            echo "${issue}"
            return
        fi
        say "#${issue}: waiting for ${waiting}" >&2
    done
}

labels_of() {
    gh issue view "$1" -R "${repo}" --json labels,state --jq '.state + ":" + ([.labels[].name] | join(","))'
}

# Creates the integration branch (from origin/main) and its worktree if they do not exist yet.
prepare_branch() {
    git -C "${root}" fetch -q origin main || return 1
    if ! git -C "${root}" ls-remote --exit-code --heads origin "${branch}" >/dev/null 2>&1; then
        say "Creating integration branch ${branch} from origin/main"
        git -C "${root}" push -q origin "origin/main:refs/heads/${branch}" || return 1
    fi
    git -C "${root}" fetch -q origin "${branch}" || return 1
    if [ ! -d "${worktree}" ]; then
        if git -C "${root}" show-ref --verify --quiet "refs/heads/${branch}"; then
            git -C "${root}" worktree add -q "${worktree}" "${branch}" || return 1
        else
            git -C "${root}" worktree add -q -b "${branch}" "${worktree}" "origin/${branch}" || return 1
        fi
        git -C "${worktree}" branch -q --set-upstream-to "origin/${branch}" "${branch}"
    fi
    gh label create agent:integrated -R "${repo}" --color 1d76db \
        --description "Done on an integration branch, waiting for it to reach main" >/dev/null 2>&1 || true
}

# Puts the worktree back on the pushed state of the branch. Unfinished work is kept in a stash.
reset_worktree() {
    local issue="$1"
    if [ -n "$(git -C "${worktree}" status --porcelain)" ]; then
        git -C "${worktree}" stash push -q -u -m "agent-queue: unfinished #${issue}"
        say "#${issue}: left uncommitted changes, stashed in ${worktree}"
    fi
    git -C "${worktree}" fetch -q origin "${branch}"
    if [ -n "$(git -C "${worktree}" log --oneline "origin/${branch}..HEAD")" ]; then
        git -C "${worktree}" branch -q -f "agent-queue/unpushed-${issue}-$(date +%s)" HEAD
        say "#${issue}: unpushed commits kept on branch agent-queue/unpushed-${issue}-*"
    fi
    git -C "${worktree}" checkout -q "${branch}"
    git -C "${worktree}" reset -q --hard "origin/${branch}"
}

prompt_for() {
    local issue="$1" resume="$2" target="$3"
    if [ -n "${branch}" ]; then
        cat <<EOF
You are running unattended in the CresoEdit overnight queue in integration-branch mode. Nobody will answer questions until morning.

Work on GitHub issue #${issue} of ${repo} as AGENTS.md §7.4 describes. The integration branch is \`${branch}\`, already checked out in the worktree ${worktree}. Work only there, with CARGO_TARGET_DIR=${target}. Do not create another branch or worktree and do not open a PR.

1. Replace agent:ready with agent:working. Read the issue with its comments. No plan comment is needed.
2. Implement it with tests and a changelog entry, on top of what is already on \`${branch}\`. Check it with ./scripts/check.sh --changed while you work.
3. Review your diff (uncommitted changes against HEAD) with a fresh reviewer at medium effort and fix every confirmed finding (./scripts/check.sh --changed again).
4. Run the full ./scripts/check.sh once until it ends with CHECKS PASSED. Everything on \`${branch}\` counts as yours: fix failures there too.
5. Append a section for #${issue} to ${handoff_file} at the worktree root (create it with the heading "# Hand-over: ${branch}" if missing): what changed, new settings and their defaults, render counts if they changed, risk, and a **Manual test** list with numbered steps, the expected result, and what would show a regression. Write "Nothing to try by hand." when that is true.
6. Make one commit with the code and ${handoff_file}: subject like a commit title ending in "(#${issue})", body ending with the line "Closes #${issue}". Push it to origin ${branch} (pull --rebase first if the push is rejected).
7. Replace agent:working with agent:integrated and comment on the issue with the commit hash and "integrated on \`${branch}\`".

Rules for this run:
- Work only on #${issue}. Do not touch other issues, other branches, or the main checkout's working tree.
- For product questions the issue does not settle: comment on the issue, replace the label with agent:blocked, and stop without committing.
- If you cannot finish: comment what is left, replace agent:working with agent:blocked, and stop without committing.
- When you stop, #${issue} must not carry agent:working any more.
${resume}
End with a short summary: outcome, commit hash, and what needs a manual test.
EOF
        return
    fi
    cat <<EOF
You are running unattended in the CresoEdit overnight queue. Nobody will answer questions until morning.

Work on GitHub issue #${issue} of ${repo} exactly as AGENTS.md §7 describes for unattended work (the work-issue skill): replace agent:ready with agent:working, create a worktree branch agent/${issue}-<slug> from the latest origin/main with CARGO_TARGET_DIR=${target}, post the plan as an issue comment, implement it with tests and a changelog entry (checked with ./scripts/check.sh --changed), review the diff with a fresh reviewer and fix the findings, commit, run the full ./scripts/check.sh once until it ends with CHECKS PASSED., open the PR, then merge it per §7.3 (with a Manual test section and the needs-manual-test label when a person still has to try something) without waiting for CI: the local check.sh on the final commit is the merge gate, because GitHub's macOS runners are often not assigned for hours.

Rules for this run:
- Work only on #${issue}. Do not touch other issues, other agent/* branches, or the main checkout's working tree.
- For product questions the issue does not settle: comment on the issue, replace the label with agent:blocked, and stop.
- If you cannot finish (for example checks keep failing for reasons outside this issue): comment what is left, replace agent:working with agent:blocked, and stop.
- When you stop, #${issue} must not carry agent:working any more.
- Remove your worktree when you are done (§7.2 step 8).
- Other agents may work on other issues at the same time, each in its own worktree. Before merging, fetch origin/main: if it moved since your full check, rebase (AGENTS.md §7.3: ./scripts/check.sh --changed without conflicts, the full check after resolving conflicts), push, then merge.
${resume}
End with a short summary: outcome, PR link, and what needs a manual test.
EOF
}

run_issue() {
    local issue="$1" attempt="$2" target="$3" resume="" log status start
    if [ "${attempt}" -gt 1 ]; then
        if [ -n "${branch}" ]; then
            resume="- A previous run on this issue was interrupted. Check the issue comments, uncommitted changes in the worktree, and whether a commit for #${issue} is already on origin/${branch}, and continue from there."
        else
            resume="- A previous run on this issue was interrupted. Check the issue comments, an existing agent/${issue}-* branch or worktree, and an open PR, and continue from there."
        fi
    fi
    log="${log_dir}/issue-${issue}-run${attempt}.jsonl"
    say "#${issue}: starting run ${attempt} (${model}, target ${target#"${root}"/}), log ${log}"
    (
        if [ -n "${branch}" ]; then cd "${worktree}" || exit 1; fi
        export CARGO_TARGET_DIR="${target}"
        exec "${claude_bin}" -p "$(prompt_for "${issue}" "${resume}" "${target}")" \
            --model "${model}" --permission-mode auto \
            --output-format stream-json --verbose
    ) >"${log}" 2>&1 &
    local pid=$!
    start=${SECONDS}
    while kill -0 "${pid}" 2>/dev/null; do
        if (( SECONDS - start > max_seconds )); then
            say "#${issue}: time limit reached, stopping the agent"
            kill "${pid}" 2>/dev/null
            sleep 5
            kill -9 "${pid}" 2>/dev/null
            break
        fi
        sleep 30
    done
    wait "${pid}"
    status=$?
    # Final summary from the stream for the queue log.
    jq -r 'select(.type == "result") | .result // empty' "${log}" 2>/dev/null \
        >"${log_dir}/issue-${issue}-summary.md"
    say "#${issue}: agent exited with status ${status} after $(( (SECONDS - start) / 60 )) min"
}

hit_usage_limit() {
    grep -qiE 'usage limit|rate[ _-]?limit|limit reached|"status":429|overloaded' "$1"
}

give_up_on() {
    local issue="$1" why="$2"
    gh issue edit "${issue}" -R "${repo}" --remove-label agent:working --remove-label agent:ready \
        --add-label agent:blocked >/dev/null
    gh issue comment "${issue}" -R "${repo}" --body "Overnight queue: ${why} The agent's log is in \`target/agent-queue/\` on the machine that ran the queue." >/dev/null
    say "#${issue}: marked agent:blocked (${why})"
}

# Removes HANDOFF.md from the branch and opens the PR into main with the hand-over as its body.
finish_branch() {
    local body="${log_dir}/finish-pr-body.md" closes existing
    prepare_branch || { echo "Could not prepare ${branch}." >&2; exit 1; }
    if [ -n "$(git -C "${worktree}" status --porcelain)" ]; then
        echo "${worktree} has uncommitted changes. Commit or stash them first." >&2
        exit 1
    fi
    git -C "${worktree}" pull -q --ff-only origin "${branch}" || exit 1
    closes="$(git -C "${worktree}" log --format=%B origin/main..HEAD \
        | grep -oiE '^(closes|fixes|resolves) #[0-9]+$' | grep -oE '[0-9]+' | sort -un)"
    {
        if [ -f "${worktree}/${handoff_file}" ]; then
            cat "${worktree}/${handoff_file}"
        else
            echo "# Hand-over: ${branch}"
        fi
        echo
        for n in ${closes}; do echo "Closes #${n}"; done
        echo
        echo "🤖 Generated with [Claude Code](https://claude.com/claude-code)"
    } >"${body}"
    if [ -f "${worktree}/${handoff_file}" ]; then
        git -C "${worktree}" rm -q "${handoff_file}"
        git -C "${worktree}" commit -q -m "Remove the ${branch} hand-over before merging into main" || exit 1
        git -C "${worktree}" push -q origin "${branch}" || exit 1
    fi
    existing="$(gh pr list -R "${repo}" --head "${branch}" --base main --state open --json url --jq '.[0].url // empty')"
    if [ -n "${existing}" ]; then
        gh pr edit "${existing}" -R "${repo}" --body-file "${body}" >/dev/null
        echo "Updated ${existing}"
    else
        gh pr create -R "${repo}" --base main --head "${branch}" --label needs-manual-test \
            --title "Integrate ${branch}" --body-file "${body}"
    fi
    echo "Hand-over: ${body}"
}

if [ "${finish}" -eq 1 ]; then
    finish_branch
    exit 0
fi

if [ -z "${claude_bin}" ] || [ ! -x "${claude_bin}" ]; then
    echo "Claude Code binary not found. Set CRESO_QUEUE_CLAUDE." >&2
    exit 1
fi
say "Queue started with ${claude_bin} ($("${claude_bin}" --version 2>/dev/null | head -1)), model ${model}"
if [ -n "${branch}" ]; then
    say "Integration branch ${branch}, worktree ${worktree}"
fi
say "Order: $(queue_order | tr '\n' ' ')"
skipped="$(other_platform_issues | tr '\n' ' ')"
if [ -n "${skipped}" ]; then
    say "Skipped on ${host_platform}: ${skipped}"
fi
if [ "${dry_run}" -eq 1 ]; then
    exit 0
fi
if [ -n "${branch}" ]; then
    prepare_branch || { say "Could not prepare the integration branch ${branch}."; exit 1; }
fi

# Runs one issue to its end (retrying after usage limits) and writes `ok` or `failed` to
# ${log_dir}/issue-N.result.
process_issue() {
    local issue="$1" target="$2" attempt=1 state log
    while true; do
        if [ -n "${branch}" ] && [ "${attempt}" -eq 1 ]; then
            reset_worktree "${issue}"
        fi
        run_issue "${issue}" "${attempt}" "${target}"
        state="$(labels_of "${issue}")"
        log="${log_dir}/issue-${issue}-run${attempt}.jsonl"
        if [[ "${state}" == CLOSED:* ]]; then
            # Merged (or closed by the agent): done, even if a working label was left behind.
            gh issue edit "${issue}" -R "${repo}" --remove-label agent:working --remove-label agent:ready >/dev/null 2>&1
            say "#${issue}: finished (${state})"
            echo ok >"${log_dir}/issue-${issue}.result"
            return
        fi
        if [[ "${state}" != *agent:working* && "${state}" != *agent:ready* ]]; then
            say "#${issue}: finished (${state})"
            echo ok >"${log_dir}/issue-${issue}.result"
            return
        fi
        if hit_usage_limit "${log}" && [ "${attempt}" -le "${max_limit_retries}" ]; then
            say "#${issue}: usage limit hit, waiting $(( limit_wait / 60 )) min before resuming"
            sleep "${limit_wait}"
            attempt=$(( attempt + 1 ))
            continue
        fi
        give_up_on "${issue}" "the run ended without finishing the issue (labels: ${state})."
        echo failed >"${log_dir}/issue-${issue}.result"
        return
    done
}

# Cargo target folder of a worker slot. A single worker keeps the shared target/.
target_for_slot() {
    if [ "${workers}" -eq 1 ]; then
        echo "${root}/target"
    else
        echo "${root}/target/worker-$1"
    fi
}

failures=0
started=0
declare -a slot_pid slot_issue
for (( slot = 1; slot <= workers; slot++ )); do
    slot_pid[slot]=""
    slot_issue[slot]=""
done
while true; do
    # Collect finished workers.
    busy=0
    for (( slot = 1; slot <= workers; slot++ )); do
        pid="${slot_pid[slot]}"
        [ -n "${pid}" ] || continue
        if kill -0 "${pid}" 2>/dev/null; then
            busy=$(( busy + 1 ))
            continue
        fi
        wait "${pid}" 2>/dev/null
        if [ "$(cat "${log_dir}/issue-${slot_issue[slot]}.result" 2>/dev/null)" = "ok" ]; then
            failures=0
        else
            failures=$(( failures + 1 ))
        fi
        slot_pid[slot]=""
        slot_issue[slot]=""
    done
    if [ "${failures}" -ge "${max_failures}" ]; then
        say "${failures} issues in a row ended without a result. Waiting for running workers, then stopping."
        wait
        exit 1
    fi
    if [ "${once}" -eq 1 ] && [ "${started}" -ge 1 ]; then
        if [ "${busy}" -eq 0 ]; then
            break
        fi
        sleep 30
        continue
    fi
    # Start an issue in a free slot.
    free=""
    for (( slot = 1; slot <= workers; slot++ )); do
        if [ -z "${slot_pid[slot]}" ]; then
            free="${slot}"
            break
        fi
    done
    if [ -n "${free}" ]; then
        issue="$(next_issue "${slot_issue[@]}")"
        if [ -n "${issue}" ]; then
            process_issue "${issue}" "$(target_for_slot "${free}")" &
            slot_pid[free]=$!
            slot_issue[free]="${issue}"
            started=$(( started + 1 ))
            # Give the agent time to take agent:ready off before the next pick.
            sleep 60
            continue
        fi
        if [ "${busy}" -eq 0 ]; then
            say "No agent:ready issue can start (queue empty, or all wait for open dependencies). Done."
            break
        fi
    fi
    sleep 60
done
if [ -n "${branch}" ]; then
    reset_worktree "end"
    say "Hand-over: ${worktree}/${handoff_file}. When it looks good: $0 --branch ${branch} --finish"
fi
