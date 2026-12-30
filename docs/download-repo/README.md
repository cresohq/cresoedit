# Files for `cresohq/cresoedit-addons`

This folder mirrors the community submission setup of the download repository
[`cresohq/cresoedit-addons`](https://github.com/cresohq/cresoedit-addons). Copy it to the root
of that repository when it changes; the workflows there call the reusable workflows in this
repository (`.github/workflows/extension-submission-check.yml` and
`.github/workflows/extension-release.yml`) at `main`.

- `submissions/README.md`: the submission format and rules.
- `.github/pull_request_template.md`: asks for the same fields.
- `.github/workflows/check-submission.yml`: the read-only pull request check.
- `.github/workflows/report-submission.yml`: posts the check result on the pull request.
- `.github/workflows/publish-submission.yml`: publishes merged submissions.
- `.github/workflows/publish-extension.yml`: manual publishing, also of a submission with the
  maintainer's `allow_source_change` override.
