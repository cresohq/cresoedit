package dev.creso.edit.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import dev.creso.edit.logic.Licenses
import dev.creso.edit.logic.Notice
import dev.creso.edit.resources.Res
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** The license of the app and the notices of what it contains. */
@Composable
fun LicensesSheet(onClose: () -> Unit) {
    val open = rememberLinkOpener()
    Sheet("Licenses", onClose) {
        Muted("Copyright © 2026 CresoHQ and contributors. CresoEdit is free software and comes without any warranty.")
        for (notice in Licenses.app) NoticeRow(notice)
        QuietAction("Source Code", { open(Licenses.SOURCE_URL) }, Modifier.fillMaxWidth())
        for ((title, notices) in Licenses.parts) {
            Heading(title)
            for (notice in notices) NoticeRow(notice)
        }
    }
}

@Composable
private fun NoticeRow(notice: Notice) {
    val navigator = LocalNavigator.current
    Row(
        Modifier.fillMaxWidth().heightIn(min = 48.dp).clip(RoundedCornerShape(10.dp)).background(Creso.colors.elevated)
            .clickable(role = Role.Button) { navigator.open(Overlay.License(notice)) }
            .padding(horizontal = 12.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(notice.name)
            Muted(notice.license)
        }
        Icon(Icons.Right, null, Modifier.size(18.dp), Creso.colors.muted)
    }
}

/** The text of one license, read when it is opened. */
@Composable
fun LicenseSheet(notice: Notice, onClose: () -> Unit) {
    val navigator = LocalNavigator.current
    val paragraphs by produceState(emptyList<String>(), notice) {
        value = withContext(Dispatchers.Default) {
            Licenses.paragraphs(Res.readBytes("files/licenses/${notice.file}.txt").decodeToString())
        }
    }
    Sheet(
        notice.name, onClose, notice.license,
        actions = { IconAction(Icons.Back, "All Licenses", { navigator.open(Overlay.Licenses) }) },
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            for (paragraph in paragraphs) Text(paragraph, style = MaterialTheme.typography.bodySmall)
        }
    }
}
