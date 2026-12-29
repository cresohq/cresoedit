package dev.creso.edit.ui

import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.TextFieldValue
import dev.creso.edit.api.ChatSummary
import dev.creso.edit.live.ChatRef
import dev.creso.edit.logic.ChatTitle
import dev.creso.edit.session.ChatActions
import dev.creso.edit.session.ComputerSession

/** One thing to do with a chat. */
class ChatMenuEntry(val label: String, val icon: ImageVector, val onClick: () -> Unit)

/** Renames [chat] in a dialog; `null` when the computer cannot. */
fun renameEntry(session: ComputerSession, navigator: Navigator, chat: ChatSummary): ChatMenuEntry? {
    val max = session.maxChatTitle ?: return null
    return ChatMenuEntry("Rename", Icons.Edit) {
        navigator.open(Overlay.RenameChat(ChatRef(chat.workspaceId, chat.chatId), chat.title, max))
    }
}

/** The menu of a chat, below what opened it. */
@Composable
fun ChatMenu(isOpen: Boolean, entries: List<ChatMenuEntry>, onClose: () -> Unit) {
    DropdownMenu(isOpen, onClose, containerColor = Creso.colors.elevated) {
        for (entry in entries) {
            DropdownMenuItem(
                { Text(entry.label) },
                {
                    onClose()
                    entry.onClick()
                },
                leadingIcon = { Icon(entry.icon, null) },
            )
        }
    }
}

@Composable
fun RenameChatDialog(session: ComputerSession, overlay: Overlay.RenameChat, onClose: () -> Unit) {
    val max = overlay.maxLength
    var field by remember { mutableStateOf(TextFieldValue(overlay.title, TextRange(overlay.title.length))) }
    val focus = remember { FocusRequester() }
    val title = ChatTitle.toSave(field.text)
    val save = {
        if (title != null) {
            onClose()
            ChatActions(session).rename(overlay.chat, title)
        }
    }
    LaunchedEffect(focus) { focus.requestFocus() }
    AlertDialog(
        onDismissRequest = onClose,
        title = { Text("Rename Chat") },
        text = {
            OutlinedTextField(
                field, { field = it.copy(text = ChatTitle.typed(it.text, max)) }, Modifier.focusRequester(focus),
                singleLine = true, label = { Text("Title") },
                supportingText = if (ChatTitle.isFull(field.text, max)) ({ Text("A title has at most $max characters.") }) else null,
                keyboardOptions = KeyboardOptions(KeyboardCapitalization.Sentences, imeAction = ImeAction.Done),
                keyboardActions = KeyboardActions(onDone = { save() }),
            )
        },
        confirmButton = { TextButton(save, enabled = title != null) { Text("Save") } },
        dismissButton = { TextButton(onClose) { Text("Cancel") } },
        containerColor = Creso.colors.surface,
    )
}
