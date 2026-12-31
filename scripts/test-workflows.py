#!/usr/bin/env python3
"""Guards for the GitHub workflows (token permissions, pinned runners). Run with python3 -I.

The workflows are read with a small line-based reader instead of a YAML library, so the test
needs nothing beyond the standard library. It understands the block mappings the workflows use
for `permissions:` and the runner lists in the extension release workflow.
"""

import json
import os
import re
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path
from textwrap import dedent


# By full path: Windows looks in System32 before PATH and would start WSL's bash.exe there.
BASH = shutil.which("bash") or "bash"
WORKFLOWS = Path(__file__).resolve().parent.parent / ".github" / "workflows"
EXTENSION_RELEASE = WORKFLOWS / "extension-release.yml"
CI = WORKFLOWS / "ci.yml"
SUBMISSION_CHECK = WORKFLOWS / "extension-submission-check.yml"
# Workflows mirrored into the download repository (docs/download-repo/README.md).
DOWNLOAD_REPO = WORKFLOWS.parent.parent / "docs" / "download-repo" / ".github" / "workflows"
LINUX_PACKAGES = WORKFLOWS / "linux-packages.yml"
WINDOWS_PACKAGES = WORKFLOWS / "windows-packages.yml"
CLI_PACKAGES = WORKFLOWS / "cli-packages.yml"
APP_RELEASE = WORKFLOWS / "app-release.yml"
MOBILE_RELEASE = WORKFLOWS / "mobile-release.yml"
READ_ONLY = {"read", "none"}


def indent(line):
    return len(line) - len(line.lstrip(" "))


def content_lines(text):
    """Lines without blank lines and full-line comments."""
    return [line for line in text.splitlines() if line.strip() and not line.lstrip().startswith("#")]


def mapping_at(lines, start, key_indent):
    """Parses the `permissions:` value on `lines[start]` (inline scalar or nested mapping)."""
    value = lines[start].split(":", 1)[1].strip()
    if value:
        return value
    result = {}
    for line in lines[start + 1 :]:
        if indent(line) <= key_indent:
            break
        key, _, val = line.strip().partition(":")
        result[key.strip()] = val.split("#", 1)[0].strip()
    return result


def permissions(text):
    """Returns (workflow-level permissions, {job: job-level permissions})."""
    lines = content_lines(text)
    top = None
    jobs = {}
    in_jobs = False
    job = None
    for i, line in enumerate(lines):
        level = indent(line)
        if level == 0:
            in_jobs = line.startswith("jobs:")
            if line.startswith("permissions:"):
                top = mapping_at(lines, i, 0)
        elif in_jobs and level == 2:
            job = line.strip().rstrip(":")
        elif in_jobs and level == 4 and job and line.strip().startswith("permissions:"):
            jobs[job] = mapping_at(lines, i, 4)
    return top, jobs


def grants_write(perms):
    if isinstance(perms, str):
        return perms not in {"read-all", "{}"}
    return any(value not in READ_ONLY for value in perms.values())


def extension_runners(submission, platforms, trusted=True):
    """Run the same matrix selection as GitHub Actions."""
    block = step_block(EXTENSION_RELEASE.read_text(), "Select build runners")
    script = dedent(block.split("run: |\n", 1)[1])
    with tempfile.TemporaryDirectory() as directory:
        output = Path(directory) / "output"
        subprocess.run(
            [BASH, "-e", "-o", "pipefail"],
            input=script,
            text=True,
            check=True,
            env={
                **os.environ,
                "SUBMISSION": submission,
                "PLATFORMS": platforms,
                "TRUSTED": str(trusted).lower(),
                "GITHUB_OUTPUT": str(output),
            },
        )
        values = dict(line.split("=", 1) for line in output.read_text().splitlines())
    return json.loads(values["runners"])


def linux_package_runners(text):
    return set(re.findall(r"^\s*runner:\s*(\S+)\s*$", text, flags=re.MULTILINE))


def windows_package_runner():
    return re.search(r"^    runs-on: (windows\S+)$", job_block(WINDOWS_PACKAGES.read_text(), "package"), re.MULTILINE).group(1)


class PermissionTests(unittest.TestCase):
    def test_every_workflow_defaults_to_a_read_only_token(self):
        for path in sorted(WORKFLOWS.glob("*.yml")):
            with self.subTest(workflow=path.name):
                top, _ = permissions(path.read_text())
                self.assertIsNotNone(top, "declare a workflow-level `permissions:` block")
                self.assertFalse(grants_write(top), f"workflow-level permissions grant write: {top}")

    def test_only_the_extension_publish_job_can_write(self):
        top, jobs = permissions(EXTENSION_RELEASE.read_text())
        self.assertEqual(top, {"contents": "read"})
        writers = sorted(job for job, perms in jobs.items() if grants_write(perms))
        self.assertEqual(writers, ["publish"])
        self.assertEqual(jobs["publish"], {"contents": "write"})

    def test_reader_sees_job_level_write_access(self):
        top, jobs = permissions(
            "permissions:\n  contents: read\n\njobs:\n  build:\n    runs-on: x\n"
            "    # permissions: ignored comment\n    permissions: write-all\n"
            "  publish:\n    permissions:\n      contents: write  # releases\n"
            "      id-token: none\n    steps: []\n"
        )
        self.assertEqual(top, {"contents": "read"})
        self.assertEqual(jobs, {"build": "write-all", "publish": {"contents": "write", "id-token": "none"}})
        self.assertTrue(grants_write(jobs["build"]))
        self.assertTrue(grants_write(jobs["publish"]))
        self.assertFalse(grants_write({"contents": "read", "pull-requests": "none"}))


def step_block(text, name):
    """The lines of the step called `name`, up to the next step or job."""
    lines = text.splitlines()
    start = next(i for i, line in enumerate(lines) if line.strip() == f"- name: {name}")
    end = next(
        (i for i in range(start + 1, len(lines)) if lines[i].strip() and (
            indent(lines[i]) < indent(lines[start])
            or (lines[i].lstrip().startswith("- ") and indent(lines[i]) == indent(lines[start])))),
        len(lines),
    )
    return "\n".join(lines[start:end])


class SubmissionTests(unittest.TestCase):
    """Community submissions: third-party build code never meets a secret or a write token."""

    def test_the_pull_request_check_is_read_only_and_secret_free(self):
        for path in (SUBMISSION_CHECK, DOWNLOAD_REPO / "check-submission.yml"):
            with self.subTest(workflow=path.name):
                text = path.read_text()
                top, jobs = permissions(text)
                self.assertEqual(top, {"contents": "read"})
                self.assertEqual([job for job, perms in jobs.items() if grants_write(perms)], [])
                code = "\n".join(content_lines(text))
                self.assertNotIn("secrets", code)
                self.assertNotIn("pull_request_target", code)

    def test_community_builds_get_no_token(self):
        text = EXTENSION_RELEASE.read_text()
        block = step_block(text, "Build the submitted extension")
        self.assertIn("build-community-extension.sh", block)
        self.assertNotIn("token", block.lower())
        self.assertNotIn("secrets", block)
        check = step_block(SUBMISSION_CHECK.read_text(), "Build the extension")
        self.assertNotIn("token", check.lower())

    def test_submitted_commits_must_belong_to_the_repository(self):
        # A fork's commit is served under the parent's name; both paths must check it.
        for path in (SUBMISSION_CHECK, EXTENSION_RELEASE):
            with self.subTest(workflow=path.name):
                self.assertIn("check-submission-commit.sh", path.read_text())

    def test_submission_artifacts_are_named_per_extension(self):
        text = EXTENSION_RELEASE.read_text()
        self.assertIn("name: extension-packages-${{ inputs.submission || inputs.package }}-", text)
        self.assertIn("pattern: extension-packages-${{ inputs.submission || inputs.package }}-*", text)

    def test_download_repository_workflows(self):
        paths = sorted(DOWNLOAD_REPO.glob("*.yml"))
        self.assertEqual(
            [path.name for path in paths],
            ["check-submission.yml", "publish-extension.yml", "publish-submission.yml", "report-submission.yml"],
        )
        for path in paths:
            with self.subTest(workflow=path.name):
                top, _ = permissions(path.read_text())
                self.assertFalse(grants_write(top), f"workflow-level permissions grant write: {top}")
        # It comments with a write token, so it must not check out or run pull request files.
        report = (DOWNLOAD_REPO / "report-submission.yml").read_text()
        self.assertNotIn("actions/checkout", report)
        self.assertNotIn("download-artifact", report)


class RunnerTests(unittest.TestCase):
    def test_code_from_forks_never_uses_the_creso_runner_for_macos_ci(self):
        workflow = CI.read_text()
        for job in ("lint", "test"):
            self.assertIn(
                """runs-on: ${{ fromJSON(github.repository == 'cresohq/cresoedit' && """
                """(github.event_name != 'pull_request' || """
                """github.event.pull_request.head.repo.full_name == github.repository) && """
                """'["self-hosted","macOS","ARM64","creso-mac"]' || '"macos-15"') }}""",
                job_block(workflow, job),
            )
        self.assertEqual(workflow.count("self-hosted"), 2)
        self.assertNotIn("pull_request_target", workflow)

    def test_closing_a_pull_request_stops_only_its_macos_jobs(self):
        workflow = CI.read_text()
        closed = (WORKFLOWS / "pull-request-closed.yml").read_text()
        self.assertIn("types: [closed]", closed)
        self.assertIn("job: [lint, test]", closed)
        self.assertIn("group: ci-${{ matrix.job }}-${{ github.event.pull_request.number }}\n", closed)
        for job, otherwise in (("lint", "github.run_id"), ("test", "(github.event_name == 'push' && 'main') || github.run_id")):
            self.assertIn(
                f"group: ci-{job}-${{{{ github.event.pull_request.number || {otherwise} }}}}\n",
                job_block(workflow, job),
            )
        self.assertNotIn("concurrency:", job_block(workflow, "windows"))

    def test_only_our_own_code_from_main_builds_on_the_creso_runner(self):
        self.assertEqual(extension_runners("", "all"), ["creso-mac"])
        self.assertEqual(extension_runners("", "all", trusted=False), ["macos-15"])
        self.assertEqual(extension_runners("creso.tables", "macos"), ["creso-mac"])
        self.assertEqual(extension_runners("creso.tables", "macos", trusted=False), ["macos-15"])
        self.assertEqual(extension_runners("cresox.tables", "macos"), ["macos-15"])
        workflow = EXTENSION_RELEASE.read_text()
        self.assertIn(
            "TRUSTED: ${{ contains(fromJSON('[\"push\", \"workflow_dispatch\"]'), github.event_name) "
            "&& github.ref == 'refs/heads/main' }}",
            workflow,
        )
        self.assertIn(
            """matrix.runner == 'creso-mac' && '["self-hosted","macOS","ARM64","creso-mac"]'""",
            job_block(workflow, "build"),
        )

    def test_the_creso_runner_starts_with_an_empty_folder(self):
        # It keeps its folder between jobs: packages of an earlier build would be uploaded again.
        build = job_block(EXTENSION_RELEASE.read_text(), "build")
        clean = step_block(build, "Empty the folder of the last build")
        self.assertIn("if: runner.environment == 'self-hosted'", clean)
        self.assertLess(build.index(clean), build.index("uses: actions/checkout@"))

    def test_community_macos_builds_use_github_hosted_runners(self):
        self.assertEqual(extension_runners("jane.reverse", "macos"), ["macos-15"])
        self.assertEqual(
            extension_runners("jane.reverse", "all"),
            ["macos-15", "ubuntu-24.04", "ubuntu-24.04-arm", "windows-2025"],
        )
        self.assertIn("runner: macos-15", SUBMISSION_CHECK.read_text())

    def test_linux_extensions_build_where_the_app_packages_build(self):
        # The app packages require glibc 2.39 (Ubuntu 24.04); extensions built on a newer
        # runner would need a newer glibc than the app and fail to start there.
        app = linux_package_runners(LINUX_PACKAGES.read_text())
        self.assertEqual(app, {"ubuntu-24.04", "ubuntu-24.04-arm"})
        self.assertEqual(set(extension_runners("jane.reverse", "all")), app | {"macos-15", windows_package_runner()})
        self.assertEqual(set(extension_runners("jane.reverse", "linux")), app)

    def test_windows_extensions_build_where_the_app_packages_build(self):
        windows = windows_package_runner()
        self.assertEqual(windows, "windows-2025")
        self.assertEqual(extension_runners("jane.reverse", "windows"), [windows])
        # Language add-ons are WebAssembly and build once, on the Mac.
        self.assertEqual(extension_runners("", "windows"), ["creso-mac"])
        self.assertIn(f"runner: {windows}", SUBMISSION_CHECK.read_text())

    def test_only_community_extensions_may_miss_their_windows_package(self):
        self.assertIn(
            "continue-on-error: ${{ inputs.submission != '' && !startsWith(inputs.submission, 'creso.') "
            "&& startsWith(matrix.runner, 'windows') }}",
            job_block(EXTENSION_RELEASE.read_text(), "build"),
        )
        self.assertIn(
            "continue-on-error: ${{ matrix.platform == 'windows-x86_64' "
            "&& !startsWith(needs.validate.outputs.id, 'creso.') }}",
            job_block(SUBMISSION_CHECK.read_text(), "build"),
        )

    def test_windows_packages_need_no_visual_c_runtime(self):
        self.assertIn("check-windows-binary.py", step_block(EXTENSION_RELEASE.read_text(), "Check the Windows programs"))
        scripts = WORKFLOWS.parent.parent / "scripts"
        self.assertIn("/windows-static-crt.sh\"\n", (scripts / "build-community-extension.sh").read_text())

    def test_the_dispatch_form_offers_every_platform_choice(self):
        form = (DOWNLOAD_REPO / "publish-extension.yml").read_text()
        options = re.search(r"options: \[(.*)\]", form).group(1).split(", ")
        self.assertEqual(options, ["all", "linux", "macos", "windows"])
        for platforms in options:
            self.assertTrue(extension_runners("jane.reverse", platforms))


def job_block(text, name):
    """The lines of the top-level job called `name`, up to the next job."""
    lines = text.splitlines()
    start = lines.index(f"  {name}:")
    end = next((i for i in range(start + 1, len(lines)) if re.match(r"^ {0,2}\S", lines[i])), len(lines))
    return "\n".join(lines[start:end])


class MainTests(unittest.TestCase):
    """`main` is checked after the merge, so a failure there must reach somebody."""

    def test_the_report_waits_for_every_job_and_alone_may_write(self):
        text = CI.read_text()
        jobs = re.findall(r"^  ([\w-]+):$", text.split("\njobs:\n", 1)[1], re.MULTILINE)
        needs = re.search(r"needs: \[(.*)\]", job_block(text, "report")).group(1).split(", ")
        self.assertEqual(sorted(needs), sorted(set(jobs) - {"report", "own-extensions-changed"}))
        _, allowed = permissions(text)
        writers = {job: perms for job, perms in allowed.items() if grants_write(perms)}
        self.assertEqual(writers, {"report": {"actions": "read", "contents": "read", "issues": "write"}})
        self.assertIn("github.event_name != 'pull_request'", job_block(text, "report"))


class ReleaseCacheTests(unittest.TestCase):
    action = (WORKFLOWS.parent / "actions/release-cache/action.yml").read_text()

    def test_pre_release_ci_populates_the_same_caches_the_tags_read(self):
        prepare = job_block(CI.read_text(), "release-cache")
        self.assertIn("github.event_name == 'workflow_dispatch' && github.ref == 'refs/heads/main'", prepare)
        self.assertIn("prepare: ${{ matrix.component }}", prepare)
        images = re.search(r"image: \[(.*)\]", prepare).group(1).split(", ")
        self.assertEqual(set(images), linux_package_runners(LINUX_PACKAGES.read_text()) | {windows_package_runner()})
        for path in (LINUX_PACKAGES, WINDOWS_PACKAGES):
            package = job_block(path.read_text(), "package")
            self.assertLess(package.index("uses: ./.github/actions/release-cache"), package.index("run: ./scripts/package-"))
            self.assertNotIn("prepare:", package)
        rust = step_block(self.action, "Cache release dependencies")
        self.assertIn("shared-key:", rust)
        self.assertIn("inputs.prepare == 'rust' && github.ref == 'refs/heads/main'", rust)

    def test_voice_cache_is_for_the_exact_build_only(self):
        restore = step_block(self.action, "Restore voice and GPU transcription")
        save = step_block(self.action, "Save voice and GPU transcription")
        self.assertNotIn("restore-keys:", restore)
        key = restore.split("key: ", 1)[1]
        for part in ("runner.os", "runner.arch", "steps.image.outputs.version", "scripts/build-voice.sh",
                     "scripts/cmake/voice-windows-threads.patch", "scripts/whisper/**", "release-cache/action.yml"):
            self.assertIn(part, key)
        self.assertIn("inputs.prepare == 'voice' && github.ref == 'refs/heads/main'", save)
        self.assertIn("key: ${{ steps.voice.outputs.cache-primary-key }}", save)
        for block in (save, restore):
            self.assertIn("path: target/voice", block)

    def test_release_dependencies_match_the_package_target_and_runtime(self):
        block = step_block(self.action, "Build release dependencies")
        script = dedent(block.split("run: |\n", 1)[1])
        for system in ("Windows", "Linux"):
            with self.subTest(system=system):
                done = subprocess.run(
                    [BASH, "-eo", "pipefail"],
                    input='cargo() { echo "$RUSTFLAGS"; echo "$@"; }\n' + script,
                    env={**os.environ, "RUNNER_OS": system, "RUSTFLAGS": "-C debuginfo=0"},
                    text=True, capture_output=True, check=True,
                )
                flags, command = done.stdout.splitlines()
                self.assertIn("--release", command)
                if system == "Windows":
                    package = (WORKFLOWS.parents[1] / "scripts/package-windows.sh").read_text()
                    triple = re.search(r'^TRIPLE="([^"]+)"', package, re.MULTILINE).group(1)
                    self.assertIn(f"--target {triple}", command)
                    self.assertEqual(flags, "-C debuginfo=0 -C target-feature=+crt-static")
                else:
                    self.assertNotIn("--target", command)
                    self.assertEqual(flags, "-C debuginfo=0")


class ReleaseGateTests(unittest.TestCase):
    """A release tag builds no packages while extensions are unpublished."""

    def test_release_jobs_wait_for_the_extension_check(self):
        for path, job in (
            (LINUX_PACKAGES, "package"),
            (WINDOWS_PACKAGES, "package"),
            (APP_RELEASE, "draft"),
        ):
            with self.subTest(workflow=path.name):
                text = path.read_text()
                check = job_block(text, "extensions-released")
                self.assertIn("scripts/extensions-to-release.py --require-published", check)
                self.assertIn("needs: extensions-released", job_block(text, job))

    def test_our_extensions_are_tried_with_the_editor(self):
        own = (WORKFLOWS / "own-extensions.yml").read_text()
        test = "our_extensions_work_in_this_editor"
        self.assertEqual(own.count(f"--ignored {test}"), 2)
        source = WORKFLOWS.parent.parent / "crates/creso-extensions/src/addons/own_packages_tests.rs"
        self.assertRegex(source.read_text(), rf"#\[ignore = .*\]\nfn {test}\(")
        self.assertIn("own-extensions.yml", job_block(APP_RELEASE.read_text(), "own-extensions"))
        ci = CI.read_text()
        self.assertIn("own-extensions.yml", job_block(ci, "own-extensions"))
        for path in re.findall(r"crates/[\w/-]+", job_block(ci, "own-extensions-changed")):
            self.assertTrue((WORKFLOWS.parent.parent / path).exists(), path)

    def test_follow_ups_get_only_the_access_they_need(self):
        top, jobs = permissions((WORKFLOWS / "release.yml").read_text())
        self.assertEqual(top, {"contents": "read"})
        writers = {job: perms for job, perms in jobs.items() if grants_write(perms)}
        self.assertEqual(
            writers,
            {
                "publish-feed": {"contents": "write"},
                "announce": {"discussions": "write"},
                "publish-sdk": {"contents": "read", "id-token": "write"},
            },
        )
        # The tap is written with its own deploy key, never with this repository's token.
        cask = job_block((WORKFLOWS / "release.yml").read_text(), "homebrew-cask")
        self.assertIn("ssh-key: ${{ secrets.HOMEBREW_TAP_DEPLOY_KEY }}", cask)
        self.assertNotIn("permissions:", cask)

    def test_the_formula_follows_the_cask(self):
        formula = job_block((WORKFLOWS / "release.yml").read_text(), "homebrew-formula")
        # Both push to the tap, so they must not run at once; a failed cask does not block it.
        self.assertIn("needs: homebrew-cask", formula)
        self.assertIn("!cancelled() &&", formula)
        self.assertIn("!github.event.release.prerelease", formula)
        self.assertIn("ssh-key: ${{ secrets.HOMEBREW_TAP_DEPLOY_KEY }}", formula)
        self.assertNotIn("permissions:", formula)
        self.assertIn("sha256sum --check", formula)
        # The template is outside scripts/, and the first release adds and removes files.
        self.assertIn("            packaging/homebrew\n", formula)
        self.assertLess(formula.index("git add --all"), formula.index("git diff --cached --quiet"))


class SdkReleaseTests(unittest.TestCase):
    """The SDK reaches crates.io only through Trusted Publishing and the maintainer's approval."""

    def test_publishing_waits_for_approval_and_uses_no_stored_token(self):
        release = (WORKFLOWS / "release.yml").read_text()
        publish = job_block(release, "publish-sdk")
        self.assertIn("environment: crates-io", publish)
        self.assertIn("needs: sdk-version", publish)
        self.assertIn("if: ${{ needs.sdk-version.outputs.publish == 'true' }}", publish)
        self.assertIn("uses: rust-lang/crates-io-auth-action@", publish)
        self.assertIn("CARGO_REGISTRY_TOKEN: ${{ steps.auth.outputs.token }}", publish)
        self.assertNotIn("secrets.", publish)
        self.assertIn("sdk-release.py state", job_block(release, "sdk-version"))
        self.assertNotIn("needs:", job_block(release, "sdk-version"))

    def test_a_changed_sdk_needs_a_new_version_before_the_release(self):
        draft = job_block(APP_RELEASE.read_text(), "draft")
        self.assertIn("python3 -I scripts/sdk-release.py check-release", draft)
        self.assertLess(draft.index("check-release"), draft.index("Create or update the draft"))

    def test_ci_runs_the_semver_check(self):
        self.assertIn("python3 -I scripts/sdk-release.py semver", job_block(CI.read_text(), "sdk-semver"))


class MobileReleaseTests(unittest.TestCase):
    """The phone app is signed on the maintainer's Mac and never becomes the latest release."""

    def test_only_phone_tags_dispatches_and_published_releases_start_it(self):
        trigger = MOBILE_RELEASE.read_text().split("\non:\n", 1)[1].split("\npermissions:", 1)[0]
        self.assertIn("tags: ['mobile-v[0-9]+.[0-9]+.[0-9]+']", trigger)
        for event in ("pull_request", "branches", "workflow_run", "issue_comment"):
            self.assertNotIn(event, trigger)
        # A published release only starts the check of the latest one, never a build.
        text = MOBILE_RELEASE.read_text()
        self.assertIn("github.event_name != 'release'", job_block(text, "build"))
        self.assertIn("needs: build", job_block(text, "draft"))
        self.assertIn("needs: draft", job_block(text, "sign"))
        self.assertIn("startsWith(github.event.release.tag_name, 'mobile-v')", job_block(text, "keep-latest"))

    def test_only_the_jobs_that_touch_the_release_can_write(self):
        top, jobs = permissions(MOBILE_RELEASE.read_text())
        self.assertEqual(top, {"contents": "read"})
        self.assertEqual(
            {job: perms for job, perms in jobs.items() if grants_write(perms)},
            {
                "draft": {"contents": "write"},
                "sign": {"contents": "write", "id-token": "write", "attestations": "write"},
                "keep-latest": {"contents": "write"},
            },
        )

    def test_the_key_stays_on_the_creso_runner(self):
        text = MOBILE_RELEASE.read_text()
        sign = job_block(text, "sign")
        self.assertIn("runs-on: [self-hosted, macOS, ARM64, creso-mac]", sign)
        self.assertIn("./scripts/android-release-key.sh sign", sign)
        self.assertIn("for kind in apk aab", sign)
        self.assertIn("attest-build-provenance", sign)
        self.assertNotIn("secrets.", text)
        self.assertNotIn("KEYSTORE", text)
        self.assertNotIn("PIN_FILE", text)

    def test_the_iphone_app_never_holds_up_android_or_reaches_apple(self):
        text = MOBILE_RELEASE.read_text()
        iphone = job_block(text, "iphone")
        self.assertIn("runs-on: [self-hosted, macOS, ARM64, creso-mac]", iphone)
        self.assertIn("needs: [build, sign]", iphone)
        # Also after a failed Android signature, but never for a published release.
        self.assertIn("if: ${{ !cancelled() && needs.build.result == 'success' }}", iphone)
        self.assertNotRegex(text, r"needs:.*iphone")
        self.assertIn("./scripts/ios-release.sh credentials", iphone)
        self.assertIn("./scripts/ios-release.sh build", iphone)
        # The signed app and the log of Xcode name the owner of the Apple account.
        for word in ("ios-release.sh upload", "ios-release.sh validate", "altool", "upload-artifact", "gh release", "AuthKey"):
            self.assertNotIn(word, iphone)

    def test_no_phone_release_is_the_latest(self):
        text = MOBILE_RELEASE.read_text()
        self.assertIn("--draft --latest=false", job_block(text, "draft"))
        self.assertIn("mobile-release.py keep-latest", job_block(text, "keep-latest"))
        # The follow-ups of a desktop release only react to its own tags.
        release = (WORKFLOWS / "release.yml").read_text()
        for job in re.findall(r"^  ([a-z-]+):$", release.split("\njobs:\n", 1)[1], flags=re.MULTILINE):
            block = job_block(release, job)
            with self.subTest(job=job):
                self.assertTrue("startsWith(github.event.release.tag_name, 'v')" in block or "needs: sdk-version" in block)


class AppReleaseTests(unittest.TestCase):
    """The release build signs on the maintainer's Mac, so only tags and dispatches may start it."""

    def test_only_tags_and_dispatches_start_a_release(self):
        text = APP_RELEASE.read_text()
        trigger = text.split("\non:\n", 1)[1].split("\npermissions:", 1)[0]
        self.assertIn("tags: ['v[0-9]+.[0-9]+.[0-9]+']", trigger)
        self.assertIn("workflow_dispatch:", trigger)
        for event in ("pull_request", "branches", "workflow_run", "issue_comment"):
            self.assertNotIn(event, trigger)

    def test_only_the_draft_and_upload_jobs_can_write(self):
        top, jobs = permissions(APP_RELEASE.read_text())
        self.assertEqual(top, {"contents": "read"})
        writers = sorted(job for job, perms in jobs.items() if grants_write(perms))
        self.assertEqual(writers, ["cli-upload", "draft", "linux-upload", "macos", "windows-upload"])
        self.assertEqual(jobs["draft"], {"contents": "write"})
        attest = {"contents": "write", "id-token": "write", "attestations": "write"}
        self.assertEqual(jobs["linux-upload"], attest)
        self.assertEqual(jobs["cli-upload"], attest)
        self.assertEqual(jobs["macos"], attest)
        self.assertEqual(jobs["windows-upload"], attest)

    def test_the_macos_release_builds_on_the_creso_runner(self):
        text = APP_RELEASE.read_text()
        macos = job_block(text, "macos")
        self.assertIn("runs-on: [self-hosted, macOS, ARM64, creso-mac]", macos)
        self.assertIn("needs: draft", macos)
        self.assertIn("persist-credentials: false", macos)
        self.assertIn("if: ${{ github.repository == 'cresohq/cresoedit' }}", job_block(text, "extensions-released"))

    def test_the_windows_setup_is_signed_only_on_the_creso_runner(self):
        text = APP_RELEASE.read_text()
        upload = job_block(text, "windows-upload")
        self.assertIn("runs-on: [self-hosted, macOS, ARM64, creso-mac]", upload)
        self.assertIn("needs: [windows, cli]", upload)
        self.assertIn("persist-credentials: false", upload)
        self.assertIn('for name in "$setup" "$cli"; do\n              ./scripts/windows-release-key.sh sign', upload)
        # GitHub's Windows runner builds the packages and never sees a key.
        for build in (WINDOWS_PACKAGES, CLI_PACKAGES):
            for word in ("secrets.", "SIGNING", "windows-release-key"):
                self.assertNotIn(word, "\n".join(content_lines(build.read_text())))

    def test_every_package_is_attested(self):
        text = APP_RELEASE.read_text()
        self.assertIn("uses: ./.github/workflows/linux-packages.yml", job_block(text, "linux"))
        self.assertIn("workflow_call:", LINUX_PACKAGES.read_text())
        self.assertIn("uses: ./.github/workflows/windows-packages.yml", job_block(text, "windows"))
        self.assertIn("workflow_call:", WINDOWS_PACKAGES.read_text())
        for job in ("linux-upload", "windows-upload", "cli-upload", "macos"):
            with self.subTest(job=job):
                self.assertIn("actions/attest-build-provenance@", job_block(text, job))

    def test_every_linux_package_kind_is_uploaded_and_attested(self):
        upload = job_block(APP_RELEASE.read_text(), "linux-upload")
        script = (WORKFLOWS.parent.parent / "scripts/package-linux.sh").read_text()
        for name in ("AppImage", "deb", "tar.gz", "pkg.tar.zst"):
            with self.subTest(name=name):
                self.assertIn(f".{name}\"", script)
                self.assertIn(f".{name}\"", upload)
                self.assertIn(f"linux/*.{name}\n", upload)


class CliPackageTests(unittest.TestCase):
    """The packages of the `cresocli` command."""

    def test_the_packages_are_built_beside_the_others(self):
        text = APP_RELEASE.read_text()
        cli = job_block(text, "cli")
        self.assertIn("needs: draft", cli)
        self.assertIn("uses: ./.github/workflows/cli-packages.yml", cli)
        self.assertIn("needs: cli\n", job_block(text, "cli-upload"))

    def test_a_manual_run_builds_but_publishes_nothing(self):
        text = CLI_PACKAGES.read_text()
        trigger = text.split("\non:\n", 1)[1].split("\npermissions:", 1)[0]
        self.assertIn("workflow_dispatch:", trigger)
        self.assertIn("workflow_call:", trigger)
        # The Mac holds the signing identity, so nothing from outside may start this.
        for event in ("pull_request", "push:", "workflow_run", "issue_comment"):
            self.assertNotIn(event, trigger)
        top, jobs = permissions(text)
        self.assertEqual(top, {"contents": "read"})
        self.assertEqual(jobs, {})
        code = "\n".join(content_lines(text))
        for word in ("gh release", "secrets.", "GH_TOKEN"):
            self.assertNotIn(word, code)

    def test_only_a_manual_run_can_skip_signing(self):
        text = CLI_PACKAGES.read_text()
        call = text.split("  workflow_call:\n", 1)[1].split("\npermissions:", 1)[0]
        self.assertNotIn("macos:", call)
        signed = step_block(text, "Build, sign, and notarize")
        self.assertIn("if: ${{ inputs.macos != 'unsigned' }}", signed)
        self.assertNotIn("--unsigned", signed)
        self.assertIn("if: ${{ inputs.macos == 'unsigned' }}", step_block(text, "Build unsigned"))
        self.assertIn("runs-on: [self-hosted, macOS, ARM64, creso-mac]", job_block(text, "macos"))

    def test_every_package_is_checked_before_it_is_kept(self):
        text = CLI_PACKAGES.read_text()
        for job, step in (("linux", "Check the package in clean containers"), ("macos", "Check the package"),
                          ("windows", "Check the package")):
            with self.subTest(job=job):
                block = job_block(text, job)
                self.assertIn("check-cli-package.sh", step_block(block, step))
                self.assertLess(block.index(f"- name: {step}"), block.index("uses: actions/upload-artifact@"))
        linux = step_block(text, "Check the package in clean containers")
        for argument in ("ubuntu:22.04", "debian:12", "--network none", "-e CRESO_RELEASE_TAG"):
            self.assertIn(argument, linux)

    def test_the_names_agree_and_match_no_app_package(self):
        root = WORKFLOWS.parent.parent
        script = (root / "scripts/package-cli.sh").read_text()
        self.assertIn('NAME="cresocli-${VERSION}-${PLATFORM}.${FORMAT}"', script)
        upload = job_block(APP_RELEASE.read_text(), "cli-upload")
        self.assertIn('name="cresocli-$version-$platform.tar.gz"', upload)
        platforms = re.search(r"for platform in (.*); do", upload).group(1).split()
        # The one for Windows is signed first, on the Mac.
        windows = job_block(APP_RELEASE.read_text(), "windows-upload")
        self.assertIn('cli="cresocli-$version-windows-x86_64.zip"', windows)
        self.assertEqual(sorted(set(re.findall(r'PLATFORM="([^"]+)"', script))), sorted([*platforms, "windows-x86_64"]))
        # The artifacts must not land in the folder of the app's packages either.
        artifacts = re.findall(r"name: (cresocli-\S+)", CLI_PACKAGES.read_text())
        self.assertEqual(len(artifacts), 3)
        self.assertIn("pattern: cresocli-{linux,macos}-*", upload)
        self.assertIn("name: cresocli-windows-x86_64\n", windows)
        self.assertIn("pattern: cresoedit-linux-*", job_block(APP_RELEASE.read_text(), "linux-upload"))


class ArchiveTestTests(unittest.TestCase):
    """Language packs are loaded by the ignored archive tests before publishing."""

    ROOT = WORKFLOWS.parent.parent
    SOURCES = {
        "CRESO_ADDON_DIR": ROOT / "crates/creso-ui/src/language_addons/tests.rs",
    }

    def test_packages_are_tested_after_building_and_before_upload(self):
        text = EXTENSION_RELEASE.read_text()
        build = text.index("- name: Build the language pack")
        check = text.index("- name: Test the packaged archives")
        upload = text.index("uses: actions/upload-artifact@")
        self.assertLess(build, check)
        self.assertLess(check, upload)
        self.assertIn("if: inputs.submission == ''", step_block(text, "Test the packaged archives"))

    def test_every_archive_test_runs_and_the_filters_match(self):
        lines = step_block(EXTENSION_RELEASE.read_text(), "Test the packaged archives").splitlines()
        for variable, source in self.SOURCES.items():
            with self.subTest(variable=variable):
                # `VARIABLE=… \` sets the variable for the `cargo test` on the next line.
                at = next(i for i, line in enumerate(lines) if f"{variable}=" in line)
                command = lines[at + 1].strip()
                self.assertTrue(command.startswith("cargo test --locked"), command)
                filters = command.split(" -- --ignored ", 1)[1].split()
                # libtest runs every test whose name contains one of the filters.
                tests = re.findall(rf'#\[ignore = "[^"]*{variable}[^"]*"\]\s*fn (\w+)', source.read_text())
                self.assertTrue(tests)
                for test in tests:
                    self.assertTrue(any(name in test for name in filters), f"{test} is not run")


if __name__ == "__main__":
    unittest.main()
