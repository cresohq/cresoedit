package dev.creso.edit.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import dev.creso.edit.live.ChatRef
import dev.creso.edit.session.ComputerSession
import dev.creso.edit.session.OpenChat
import dev.creso.edit.session.Take
import kotlin.time.Duration

/** Takes the place of the message field while the microphone is on. */
@Composable
fun RecordingBar(session: ComputerSession, chat: OpenChat, take: Take, onSend: () -> Unit) {
    val dictation = LocalApp.current.dictation
    Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(6.dp)) {
        if (take.timeLeft != null) {
            Text(
                "The recording ends at ${clock(Take.LONGEST)}.",
                Modifier.padding(start = 12.dp).semantics { liveRegion = LiveRegionMode.Polite },
                Creso.colors.warn, style = MaterialTheme.typography.bodySmall,
            )
        }
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(4.dp), Alignment.CenterVertically) {
            IconAction(Icons.Close, "Discard recording", { dictation.discard(chat.composer) })
            Levels(take, Modifier.weight(1f).height(40.dp))
            Text(
                clock(take.length), Modifier.padding(horizontal = 6.dp),
                if (take.timeLeft == null) Creso.colors.text else Creso.colors.warn,
            )
            RoundButton(Icons.Check, "Put the text into the message", Creso.colors.text) { dictation.write(session, chat) }
            RoundButton(Icons.Send, "Stop and send", Creso.colors.accent) { dictation.write(session, chat, onSend) }
        }
    }
}

/** How loud the last moments were, so that the user sees that the phone hears them. */
@Composable
private fun Levels(take: Take, modifier: Modifier) {
    val color = Creso.colors.accent
    Canvas(modifier.semantics { contentDescription = "Recording" }) {
        val step = size.width / Take.SHOWN_LEVELS
        val levels = take.levels
        levels.forEachIndexed { index, level ->
            val x = size.width - (levels.size - index - 0.5f) * step
            val half = (level * size.height / 2).coerceAtLeast(1.dp.toPx())
            drawLine(color, Offset(x, center.y - half), Offset(x, center.y + half), step * 0.6f, StrokeCap.Round)
        }
    }
}

/** What happens to a recording after the microphone is off; the message field stays usable. */
@Composable
fun TakeStrip(session: ComputerSession, chat: OpenChat, take: Take, onSend: () -> Unit) {
    val dictation = LocalApp.current.dictation
    when (take.stage) {
        Take.Stage.Recording -> Unit
        Take.Stage.Writing -> Strip {
            Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
                CircularProgressIndicator(Modifier.size(18.dp), Creso.colors.accent, strokeWidth = 2.dp)
                Text("Writing down ${clock(take.length)}…", Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
                TextButton({ dictation.stopWriting(chat.composer) }) { Text("Cancel") }
            }
        }
        Take.Stage.Kept -> Strip {
            Text("Recording, ${clock(take.length)}", style = MaterialTheme.typography.bodyMedium)
            take.problem?.let { Muted(it) }
            Row(Modifier.fillMaxWidth(), Arrangement.End, Alignment.CenterVertically) {
                TextButton({ dictation.discard(chat.composer) }) { Text("Discard", color = Creso.colors.danger) }
                TextButton({ dictation.write(session, chat) }) { Text("Write Down") }
                TextButton({ dictation.write(session, chat, onSend) }) { Text("Send") }
            }
        }
    }
}

/** Controls what is read aloud or paused in this chat, wherever the reply is on the screen. */
@Composable
fun ReadingStrip(session: ComputerSession, chat: ChatRef) {
    val reading = LocalApp.current.reading
    val state = reading.state?.takeIf { it.reply.chat == chat } ?: return
    val status = when {
        !state.playing -> "Paused"
        state.onlyAnswer && state.hasEarlierNotes -> "Reading summary…"
        else -> "Reading the reply…"
    }
    Strip {
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(4.dp), Alignment.CenterVertically) {
            Text(status, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
            if (state.hasEarlierNotes) {
                TextButton({ reading.setOnlyAnswer(session.api, !state.onlyAnswer) }) {
                    Text(if (state.onlyAnswer) "Full" else "Summary")
                }
            }
            if (state.playing) {
                IconAction(Icons.Pause, "Pause reading", reading::pause)
            } else {
                IconAction(Icons.Play, "Resume reading", { reading.resume(session.api) }, tint = Creso.colors.accent)
            }
            IconAction(Icons.Close, "Stop reading", reading::stop)
        }
    }
}

@Composable
private fun Strip(content: @Composable () -> Unit) {
    Column(
        Modifier.fillMaxWidth().heightIn(min = 48.dp).background(Creso.colors.elevated, RoundedCornerShape(12.dp))
            .padding(horizontal = 12.dp, vertical = 4.dp).semantics { liveRegion = LiveRegionMode.Polite },
        Arrangement.Center,
    ) { content() }
}

private fun clock(length: Duration): String =
    length.toComponents { minutes, seconds, _ -> "$minutes:${seconds.toString().padStart(2, '0')}" }
