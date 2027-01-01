# Updates

CresoEdit checks for new releases on its own and installs them when you agree. Turn automatic checks off under **Settings → Application → Updates → Check for updates automatically** (`auto_check_updates`, on by default).

## macOS

- Updates use Sparkle with signed update packages from the CresoEdit release feed on GitHub.
- With automatic checks on, CresoEdit checks shortly after launch, then every hour while it is open.
- Check by hand with **CresoEdit → Check for Updates…** or **Check Now** under **Settings → Application → Updates**.

## Linux

- With automatic checks on, CresoEdit looks for a new GitHub release at most once a day, in the background.
- Check by hand with **Check for Updates…** in the window menu or **Check Now** in Settings.
- **AppImage and `.tar.gz` installs** download the update, verify its checksum, replace themselves, and offer a restart (**Restart to finish the update**).
- **AppImage managers** such as AppManager, Gear Lever, and AppImageUpdate recognize the CresoEdit AppImage and can update it themselves. They download only the parts that changed (from the `.zsync` file on each release). Updating from inside CresoEdit keeps working alongside them.
- **`.deb` installs** download the new package for your system's installer; install it with `sudo apt install ./cresoedit_*.deb`.
- **pacman installs** (Arch-based systems, `.pkg.tar.zst`) download the new package to your downloads folder and verify its checksum. **Copy Command** copies the `sudo pacman -U …` command that installs it; run it in a terminal, then restart CresoEdit. `pacman -Syu` does not update CresoEdit, as it is not in a pacman repository.

## Windows

- With automatic checks on, CresoEdit looks for a new GitHub release at most once a day, in the background. Check by hand with **Check for Updates…** in the window menu or **Check Now** in Settings.
- **Setup installs** update from inside the app: **Download** fetches the new setup program and checks its signature, **Restart and Install** closes CresoEdit, installs the update, and opens CresoEdit again. If the update fails, the previous version stays and opens instead, and CresoEdit tells you why on its next start. The portable ZIP is never updated in place. Settings, history, chats, and extensions live in `%APPDATA%\cresoedit\`, and neither updating nor uninstalling touches them.
- **Setup installs by hand:** quit CresoEdit and run the newer `…-setup.exe`. It keeps your earlier Explorer and `PATH` choices and moves files you added to the install folder into the new version. If CresoEdit or one of its files is still open, setup stops and changes nothing. If a later step fails, it puts the previous version back. If a file of the new version is open at that moment, setup cannot move the folders back. It then leaves the new version working, keeps the previous one in a `CresoEdit.setup-old-…` folder next to the install folder, and names that folder in its message. Delete that folder once CresoEdit starts, or run setup again. Setup refuses to install an older version over a newer one unless you pass `--allow-downgrade`; that is also how you go back to an earlier version.
- The Start menu entry, and CresoEdit after an update, start in your user folder rather than in the install folder, so terminals and helpers CresoEdit starts do not keep the next update from replacing that folder.
- **Uninstall** from **Installed apps** in Windows Settings, or run `uninstall.exe uninstall` in the install folder. It removes the program files, the Start menu entry, and the Explorer and `PATH` entries that still point at this install. Files you added to the folder stay.
- **Portable ZIP:** quit CresoEdit and replace the unpacked `CresoEdit` folder with the new one.

## Agents that work during an update

On macOS and Linux you can update and restart CresoEdit while agents work: they [go on](agents.md#agents-go-on-while-cresoedit-is-closed), and the chats change to the new version as soon as they are done. A notice names the chats it waits for and offers **Stop and update now**.

## Update status

**Settings → Application → Updates** shows the **Current version** and the **Update status**: up to date, checking, update available, downloading, or downloaded.

## Release notes

Every release lists its changes in the changelog (`CHANGELOG.md` in the repository and the GitHub release page).

After an update, the first start of the installed app (macOS, Linux, or Windows Setup) shows what is new in a **What's Changed** dialog. If you skipped versions, it has the notes of every version since the one you used before, the oldest at the top and the new one at the end. Mentioned GitHub users (`@name`) and issue or pull request numbers (`#123`) are links you can click, as on the GitHub release page.

## Agent CLIs

Agent CLIs are updated separately from CresoEdit. CresoEdit checks their versions the first time you use an agent feature and every four hours after that, and installs newer versions on its own: a short notice says when one was updated (for example "Updated Claude Code (0.120.0)"). Chats that are already open keep running on the previous version; new chats use the new one. Each new version is tried once per session; if that update fails, the toast below offers it again.

Claude Code is installed from the newest `claude-agent-acp` release on GitHub, checked against the SHA-256 GitHub lists for the download, so new Claude Code versions and models arrive without a CresoEdit update. When GitHub cannot be asked (no connection, or its limit of 60 requests per hour for your network is used up), a new install uses the release built into CresoEdit. An update then keeps your version and says why, unless the built-in release is newer.

Turn automatic installs off under **Settings → Application → Updates → Update agent CLIs automatically** (`auto_update_agent_clis`). Then, and when an update failed, a toast in the bottom-right corner says "CLI update available" or "N CLI updates available". **Update** (or **Update All**) updates them, as does **Update** in **Settings → Providers**. **Later** (or ×) hides the toast, also after a restart, until a CLI offers a newer version than the one you postponed or another CLI becomes outdated. **Settings → Providers** keeps showing the available updates.

## Extensions

A number on the gear in the status bar counts updates for extensions and language packs. Open **Settings → Extensions** or **Settings → Languages** to compare versions and choose **Update** or **Update all**. See [Updating extensions](extensions.md#updating) for the startup notification and automatic check setting.
