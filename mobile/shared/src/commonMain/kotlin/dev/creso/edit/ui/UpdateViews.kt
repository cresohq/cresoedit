package dev.creso.edit.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import dev.creso.edit.session.AppUpdates

private const val TESTER_GROUP = "https://groups.google.com/g/cresoedit-android-testers/about"

/** Points out a new version until it is installed or put off. */
@Composable
fun UpdateBanner(updates: AppUpdates) {
    val version = updates.announced ?: return
    val open = rememberLinkOpener()
    Banner("App version $version is available.", Modifier.padding(horizontal = 12.dp, vertical = 4.dp), Creso.colors.accent) {
        QuietAction("Later", updates::hide)
        FilledAction("Download", { open(AppUpdates.pageOf(version)) })
    }
}

/** The switch, and the new version even after it was put off. */
@Composable
fun UpdateSettings(updates: AppUpdates) {
    val installed = updates.installed ?: return
    val open = rememberLinkOpener()
    val text = "Asks GitHub at most once a day, when you open the app. You have version $installed."
    SwitchRow("Check for Updates", text, updates.isEnabled, updates::enable)
    updates.available?.let { version ->
        FilledAction("Download Version $version", { open(AppUpdates.pageOf(version)) }, Modifier.fillMaxWidth())
    }
}

/** Where people sign up to test the app on Google Play. Only the download from GitHub asks for testers. */
@Composable
fun TesterSignUp(updates: AppUpdates) {
    if (updates.installed == null) return
    val open = rememberLinkOpener()
    Row(
        Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text("Google Play Testers")
            Muted("Help bring the app to Google Play: join the group, then keep the test version installed for 14 days once the test starts.")
        }
        QuietAction("Join", { open(TESTER_GROUP) }, description = "Join the Google Play testers")
    }
}
