package dev.creso.edit.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.creso.edit.logic.Suggestion
import dev.creso.edit.logic.TypedWord
import dev.creso.edit.session.Composer
import dev.creso.edit.session.Suggestions

private val ListShape = RoundedCornerShape(12.dp)

/** What fits the `/word` or `@word` at the caret, or why nothing can be picked. */
@Composable
fun SuggestionList(suggestions: Suggestions, modifier: Modifier = Modifier) {
    if (!suggestions.isOpen) return
    val rows = suggestions.rows
    val note = suggestions.note
    val title = if (suggestions.word?.kind == TypedWord.Kind.File) "Project files" else "Commands and skills"
    Row(
        modifier.fillMaxWidth().clip(ListShape).background(Creso.colors.elevated).border(1.dp, Creso.colors.border, ListShape)
            .semantics { paneTitle = title },
    ) {
        if (note != null) {
            Muted(note, Modifier.weight(1f).align(Alignment.CenterVertically).padding(12.dp).semantics { liveRegion = LiveRegionMode.Polite })
        } else {
            val state = rememberLazyListState()
            // The best match stays in view while typing changes the list.
            LaunchedEffect(rows) { state.scrollToItem(0) }
            LazyColumn(Modifier.weight(1f), state) {
                items(rows) { row -> SuggestionRow(row) { suggestions.pick(row) } }
            }
        }
        IconAction(Icons.Close, "Close list", suggestions::close)
    }
}

@Composable
private fun SuggestionRow(row: Suggestion, onPick: () -> Unit) = when (row) {
    is Suggestion.Command -> {
        val hint = row.command.inputHint?.let { " <${it.removeSurrounding("<", ">")}>" }.orEmpty()
        PickLine(Icons.Terminal, "/${row.command.name}", hint, row.command.description, onPick)
    }
    is Suggestion.Skill -> PickLine(Icons.Skill, row.text, " Skill", row.skill.description, onPick)
    is Suggestion.File -> {
        val icon = if (row.file.folder) Icons.Folder else Icons.File
        PickLine(icon, row.file.name, "", row.file.parent, onPick)
    }
}

@Composable
private fun PickLine(icon: ImageVector, name: String, hint: String, detail: String, onPick: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable(role = Role.Button, onClick = onPick)
            .padding(horizontal = 12.dp, vertical = 6.dp),
        Arrangement.spacedBy(10.dp),
        Alignment.CenterVertically,
    ) {
        Icon(icon, null, Modifier.size(18.dp), Creso.colors.muted)
        Column {
            Row {
                Text(
                    name, Modifier.alignByBaseline(), Creso.colors.text, style = MaterialTheme.typography.bodyMedium,
                    fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
                if (hint.isNotEmpty()) Muted(hint, Modifier.weight(1f, fill = false).alignByBaseline(), maxLines = 1)
            }
            if (detail.isNotEmpty()) Muted(detail, maxLines = 1)
        }
    }
}

/** The skills and files that go with the message, each with a button to leave it out. */
@Composable
fun PickedChips(composer: Composer) {
    if (composer.files.isEmpty() && composer.skills.isEmpty()) return
    LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        items(composer.skills) { skill -> PickedChip(Icons.Skill, skill.text) { composer.remove(skill) } }
        items(composer.files) { file -> PickedChip(Icons.File, file.text.removePrefix("@")) { composer.remove(file) } }
    }
}

@Composable
private fun PickedChip(icon: ImageVector, label: String, onRemove: () -> Unit) {
    Row(
        Modifier.clip(ListShape).background(Creso.colors.elevated).padding(start = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(icon, null, Modifier.size(16.dp), Creso.colors.muted)
        Text(
            label, Modifier.padding(start = 6.dp).widthIn(max = 200.dp), Creso.colors.text,
            style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis,
        )
        IconAction(Icons.Close, "Remove $label", onRemove, Modifier.size(40.dp))
    }
}
