#!/usr/bin/env bash
# Overnight queue: works through GitHub issues labeled `agent:ready`, one at a time, each with a
# fresh Claude Code agent that follows AGENTS.md §7. Stand-in until the in-app Autopilot (#9).
#
#   caffeinate -i -s ./scripts/agent-queue.sh            run until the queue is empty
#   ./scripts/agent-queue.sh --once                      run one issue, then stop
#   ./scripts/agent-queue.sh --dry-run                   show the order, run nothing
#
# Bash reads a running script from the file as it goes: while a queue runs, change this file only
# by replacing it (write a new file and `mv` it over), never by editing it in place.
#
# Order: issues labeled `priority` first, then oldest first. An issue whose body says
# "Depends on #N" waits until #N is closed (its PR merged). Logs: target/agent-queue/.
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

bundled="${HOME}/.npm-global/lib/node_modules/@agentclientprotocol/claude-agent-acp/node_modules/@anthropic-ai/claude-agent-sdk-darwin-arm64/claude"
if [ -n "${CRESO_QUEUE_CLAUDE:-}" ]; then
    claude_bin="${CRESO_QUEUE_CLAUDE}"
elif [ -x "${bundled}" ]; then
    claude_bin="${bundled}"
else
    claude_bin="$(command -v claude || true)"
fi

once=0
dry_run=0
for arg in "$@"; do
    case "${arg}" in
        --once) once=1 ;;
        --dry-run) dry_run=1 ;;
        *)
            echo "Usage: $0 [--once] [--dry-run]" >&2
            exit 2
            ;;
    esac
done

log_dir="${root}/target/agent-queue/$(date +%Y-%m-%d_%H%M)"
mkdir -p "${log_dir}"

say() {
    echo "[$(date +%H:%M:%S)] $*" | tee -a "${log_dir}/queue.log"
}

# Issue numbers in queue order: `priority` first, then oldest first.
queue_order() {
    gh issue list -R "${repo}" --label agent:ready --state open --limit 100 \
        --json number,createdAt,labels \
        --jq 'sort_by([([.labels[].name] | index("priority") | not), .createdAt]) | .[].number'
}

# Open issues that `issue` names as "Depends on #N" in its body (merged PRs close their issue).
open_dependencies() {
    local dep
    for dep in $(gh issue view "$1" -R "${repo}" --json body --jq '.body' \
        | grep -oiE 'depends on #[0-9]+' | grep -oE '[0-9]+' | sort -u); do
        if [ "$(gh issue view "${dep}" -R "${repo}" --json state --jq '.state' 2>/dev/null)" = "OPEN" ]; then
            printf '#%s ' "${dep}"
        fi
    done
}

# First issue in queue order whose dependencies are all closed.
next_issue() {
    local issue waiting
    for issue in $(queue_order); do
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

prompt_for() {
    local issue="$1" resume="$2"
    cat <<EOF
You are running unattended in the CresoEdit overnight queue. Nobody will answer questions until morning.

Work on GitHub issue #${issue} of ${repo} exactly as AGENTS.md §7 describes for unattended work (the work-issue skill): replace agent:ready with agent:working, create a worktree branch agent/${issue}-<slug> from the latest origin/main with CARGO_TARGET_DIR=${root}/target, post the plan as an issue comment, implement it with tests and a changelog entry, run the full ./scripts/check.sh until it ends with CHECKS PASSED., review the diff with a fresh reviewer, open the PR, then merge or hand over with needs-manual-test (§7.3) without waiting for CI: the local check.sh on the final commit is the merge gate, because GitHub's macOS runners are often not assigned for hours.

Rules for this run:
- Work only on #${issue}. Do not touch other issues, other agent/* branches, or the main checkout's working tree.
- For product questions the issue does not settle: comment on the issue, replace the label with agent:blocked, and stop.
- If you cannot finish (for example checks keep failing for reasons outside this issue): comment what is left, replace agent:working with agent:blocked, and stop.
- When you stop, #${issue} must not carry agent:working any more.
- Remove your worktree when you are done (§7.2 step 8).
${resume}
End with a short summary: outcome, PR link, and what needs a manual test.
EOF
}

run_issue() {
    local issue="$1" attempt="$2" resume="" log status start
    if [ "${attempt}" -gt 1 ]; then
        resume="- A previous run on this issue was interrupted. Check the issue comments, an existing agent/${issue}-* branch or worktree, and an open PR, and continue from there."
    fi
    log="${log_dir}/issue-${issue}-run${attempt}.jsonl"
    say "#${issue}: starting run ${attempt} (${model}), log ${log}"
    "${claude_bin}" -p "$(prompt_for "${issue}" "${resume}")" \
        --model "${model}" --permission-mode auto \
        --output-format stream-json --verbose >"${log}" 2>&1 &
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

if [ -z "${claude_bin}" ] || [ ! -x "${claude_bin}" ]; then
    echo "Claude Code binary not found. Set CRESO_QUEUE_CLAUDE." >&2
    exit 1
fi
say "Queue started with ${claude_bin} ($("${claude_bin}" --version 2>/dev/null | head -1)), model ${model}"
say "Order: $(queue_order | tr '\n' ' ')"
if [ "${dry_run}" -eq 1 ]; then
    exit 0
fi

failures=0
while true; do
    issue="$(next_issue)"
    if [ -z "${issue}" ]; then
        say "No agent:ready issue can start (queue empty, or all wait for open dependencies). Done."
        break
    fi

    attempt=1
    while true; do
        run_issue "${issue}" "${attempt}"
        state="$(labels_of "${issue}")"
        log="${log_dir}/issue-${issue}-run${attempt}.jsonl"
        if [[ "${state}" == CLOSED:* ]]; then
            # Merged (or closed by the agent): done, even if a working label was left behind.
            gh issue edit "${issue}" -R "${repo}" --remove-label agent:working --remove-label agent:ready >/dev/null 2>&1
            say "#${issue}: finished (${state})"
            failures=0
            break
        fi
        if [[ "${state}" != *agent:working* && "${state}" != *agent:ready* ]]; then
            say "#${issue}: finished (${state})"
            failures=0
            break
        fi
        if hit_usage_limit "${log}" && [ "${attempt}" -le "${max_limit_retries}" ]; then
            say "#${issue}: usage limit hit, waiting $(( limit_wait / 60 )) min before resuming"
            sleep "${limit_wait}"
            attempt=$(( attempt + 1 ))
            continue
        fi
        give_up_on "${issue}" "the run ended without finishing the issue (labels: ${state})."
        failures=$(( failures + 1 ))
        break
    done

    if [ "${failures}" -ge "${max_failures}" ]; then
        say "${failures} issues in a row ended without a result. Stopping the queue."
        exit 1
    fi
    if [ "${once}" -eq 1 ]; then
        break
    fi
done
