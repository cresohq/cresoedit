package dev.creso.edit.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import dev.creso.edit.call.CallChoice

/** In which language the user talks. */
@Composable
fun CallOptionsSheet(onClose: () -> Unit) {
    val app = LocalApp.current
    val computer = app.selected?.id ?: return
    var choice by remember { mutableStateOf(app.calls.choice(computer)) }
    fun change(next: CallChoice) {
        choice = next
        app.calls.choose(computer) { next }
    }
    Sheet("Live Options", onClose, subtitle = "Used from the next call on.".takeIf { app.calls.isRunning }) {
        Select(
            "Language", listOf(Choice<String?>(null, "Language of the ${LocalApp.current.platform.device.word}")) + CallChoice.LANGUAGES.map { (tag, name) -> Choice(tag, name) },
            choice.language, { change(choice.copy(language = it)) }, hint = "You can say yes or no to a permission in German and English. The other languages need a tap.",
        )
    }
}
