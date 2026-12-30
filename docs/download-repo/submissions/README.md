# Community extension submissions

Each file here publishes one community extension to the CresoEdit catalog. The file pins a
commit of a public GitHub repository; after the maintainer merges the pull request, CI builds
that commit for `macos-aarch64`, `linux-x86_64`, `linux-aarch64`, and `windows-x86_64`, signs
the packages into the catalog, and CresoEdit lists the extension as **Community** with its author and a
**Source** link. You need no signing key.

## Submit or update an extension

1. Start from the [extension template](https://github.com/cresohq/cresoedit/tree/main/crates/creso-extension-api/template)
   and push it to a public GitHub repository with a license file and `Cargo.lock`.
2. Fork this repository and add `submissions/<id>.toml`, named after the `id` in your
   `extension.toml`:

   ```toml
   id = "jane.reverse"
   repository = "https://github.com/jane/creso-reverse"
   commit = "0123456789abcdef0123456789abcdef01234567"
   path = "."
   license = "MIT"
   license_file = "LICENSE"
   author = "Jane Doe"
   contact = "@jane"
   ```

   | Field | Meaning |
   | --- | --- |
   | `id` | The extension ID. `creso.*` is reserved for CresoEdit's own extensions, which are published from [`cresohq/cresoedit-extensions`](https://github.com/cresohq/cresoedit-extensions) the same way. |
   | `repository` | `https://github.com/<owner>/<repository>`, public. |
   | `commit` | Full 40-character commit SHA on the repository's default branch. Branches and tags are not accepted. |
   | `path` | Folder with `extension.toml` and `Cargo.toml` (optional, default `.`). |
   | `license` | SPDX license expression. |
   | `license_file` | License file relative to the repository root (optional; otherwise `LICENSE`, `LICENSE.md`, `LICENSE.txt`, `LICENSE-MIT`, `LICENSE-APACHE`, or `COPYING` in the package folder or the root). It is published next to the packages. |
   | `author` | Name shown in CresoEdit's Extensions list. |
   | `contact` | GitHub handle or email for the review. |

3. Open a pull request that changes only this file. **Check Submission** checks that the commit
   is on the default branch of `repository` (not only in a fork), parses the manifest, checks that the ID is free
   (or yours) and not reserved, that the version is higher than the published one, that a
   license file exists, and builds the commit on all four platforms. Only the
   Windows build may fail: the extension is then published without a Windows package. It runs with a read-only
   token and no secrets, and **Report Submission** posts the result on the pull request.
4. The maintainer reviews the source at that commit and the pull request's file list (a fork can
   change the workflow that runs the check). Nothing is published before the merge.

To update, raise `version` in `extension.toml`, push, and open a pull request that changes
`commit` (and anything else that changed) in the same file. Merging a change that keeps `commit`
and `path` (for example a new `contact`) publishes nothing.

## Rules

- The extension must be a native Rust extension (`kind = "extension"`) that builds with
  `cargo build --release --locked` from `path`, producing one executable.
- An ID belongs to the repository it was first published from. Updates must come from the
  same repository; if a project moves, the maintainer publishes the first version from the new
  repository with **Actions → Publish Extension**, `submission` set to the ID and
  `allow_source_change` ticked.
- Every submission and every update is reviewed by the maintainer. There is no automatic
  approval.
