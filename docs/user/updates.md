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
- **`.deb` installs** download the new package for your system's installer; install it with `sudo apt install ./cresoedit_*.deb`.

## Windows

- CresoEdit on Windows does not check for or install updates yet: **Check for Updates…** says so and offers the release page. In-app updates are built in for setup installs but stay off until Windows releases are signed. Once they are on, **Download** fetches the new setup program and checks its signature, **Restart and Install** closes CresoEdit, installs the update, and opens CresoEdit again. If the update fails, the previous version stays and opens instead, and CresoEdit tells you why on its next start. The portable ZIP is never updated in place. Settings, history, chats, and extensions live in `%APPDATA%\cresoedit\`, and neither updating nor uninstalling touches them.
- **Setup installs:** quit CresoEdit and run the newer `…-setup.exe`. It keeps your earlier Explorer and `PATH` choices and moves files you added to the install folder into the new version. If CresoEdit or one of its files is still open, setup stops and changes nothing. If a later step fails, it puts the previous version back. If a file of the new version is open at that moment, setup cannot move the folders back. It then leaves the new version working, keeps the previous one in a `CresoEdit.setup-old-…` folder next to the install folder, and names that folder in its message. Delete that folder once CresoEdit starts, or run setup again. Setup refuses to install an older version over a newer one unless you pass `--allow-downgrade`; that is also how you go back to an earlier version.
- The Start menu entry, and CresoEdit after an update, start in your user folder rather than in the install folder, so terminals and helpers CresoEdit starts do not keep the next update from replacing that folder.
- **Uninstall** from **Installed apps** in Windows Settings, or run `uninstall.exe uninstall` in the install folder. It removes the program files, the Start menu entry, and the Explorer and `PATH` entries that still point at this install. Files you added to the folder stay.
- **Portable ZIP:** quit CresoEdit and replace the unpacked `CresoEdit` folder with the new one.

## Update status

**Settings → Application → Updates** shows the **Current version** and the **Update status**: up to date, checking, update available, downloading, or downloaded.

## Release notes

Every release lists its changes in the changelog (`CHANGELOG.md` in the repository and the GitHub release page).

The first start of a new version installed by a package (macOS app, Linux package, or the Windows setup program) opens its release notes once.

## Agent CLIs

Agent CLIs are updated separately under **Settings → Providers** (per provider, or **Update All**). CresoEdit checks their versions the first time you use an agent feature and every four hours after that.

## Extensions

Installed extensions and language packs are updated from the **Extensions** sidebar (see the `extensions` topic).
