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

## Update status

**Settings → Application → Updates** shows the **Current version** and the **Update status**: up to date, checking, update available, downloading, or downloaded.

## Release notes

Every release lists its changes in the changelog (`CHANGELOG.md` in the repository and the GitHub release page).

After an update, the first start of the installed app shows the new version's notes in a **What's Changed** dialog. Mentioned GitHub users (`@name`) and issue or pull request numbers (`#123`) are links you can click, as on the GitHub release page.

## Agent CLIs

Agent CLIs are updated separately under **Settings → Providers** (per provider, or **Update All**). CresoEdit checks their versions the first time you use an agent feature and every four hours after that. When installed CLIs have newer versions, a toast in the bottom-right corner says "CLI update available" or "N CLI updates available". **Update** (or **Update All**) updates them. **Later** (or ×) hides the toast, also after a restart, until a CLI offers a newer version than the one you postponed or another CLI becomes outdated. **Settings → Providers** keeps showing the available updates.

## Extensions

Installed extensions and language packs are updated from the **Extensions** sidebar (see the `extensions` topic).
