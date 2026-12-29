package dev.creso.edit.ui

import androidx.compose.animation.core.animate
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CornerSize
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import dev.creso.edit.logic.SwipeEnd
import dev.creso.edit.logic.SwipeRules
import kotlinx.coroutines.launch
import kotlin.math.abs
import kotlin.math.roundToInt

/**
 * A chat row that archives when swiped to the left and marks when swiped to the right. A short
 * swipe shows the button, a long one acts at once. Screen readers get both as actions.
 */
@Composable
fun SwipeRow(
    key: String,
    /** Key of the row that shows its button; opening another one closes it. */
    openRow: MutableState<String?>,
    modifier: Modifier,
    /** The row comes back after a long swipe, because archiving asks first. */
    staysOnArchive: Boolean,
    onArchive: () -> Unit,
    /** `null` when the computer cannot mark chats. */
    markLabel: String?,
    onMark: () -> Unit,
    /** Only for screen readers; `null` when the computer cannot rename chats. */
    onRename: (() -> Unit)?,
    /** Draws the card in the given shape, which is straight where the card touches the button. */
    content: @Composable (Shape) -> Unit,
) {
    val actionWidth = with(LocalDensity.current) { 88.dp.toPx() }
    val flickSpeed = with(LocalDensity.current) { 400.dp.toPx() }
    val rules = remember(actionWidth, flickSpeed) { SwipeRules(actionWidth, flickSpeed) }
    val scope = rememberCoroutineScope()
    var width by remember { mutableIntStateOf(1) }
    var reveal by remember { mutableFloatStateOf(0f) }
    var start by remember { mutableFloatStateOf(0f) }
    var moved by remember { mutableFloatStateOf(0f) }
    val canMark by rememberUpdatedState(markLabel != null)

    suspend fun slideTo(target: Float) = animate(reveal, target) { value, _ -> reveal = value }

    fun act(archive: Boolean, slideOut: Boolean) {
        openRow.value = null
        scope.launch {
            slideTo(if (archive && slideOut && !staysOnArchive) width.toFloat() else 0f)
            if (archive) onArchive() else onMark()
        }
    }
    LaunchedEffect(openRow.value) {
        if (openRow.value != key && reveal != 0f && abs(reveal) <= actionWidth) slideTo(0f)
    }

    Box(
        modifier.fillMaxWidth().clip(CardShape).onSizeChanged { width = it.width }.semantics {
            customActions = listOfNotNull(
                CustomAccessibilityAction("Archive") { onArchive(); true },
                markLabel?.let { CustomAccessibilityAction(it) { onMark(); true } },
                onRename?.let { CustomAccessibilityAction("Rename") { it(); true } },
            )
        },
    ) {
        if (reveal != 0f) {
            Box(Modifier.matchParentSize().clearAndSetSemantics {}) {
                val archive = reveal > 0
                SwipeButton(
                    if (archive) Icons.Archive else Icons.Bookmark,
                    if (archive) "Archive" else markLabel.orEmpty(),
                    if (archive) Creso.colors.danger else Creso.colors.accent,
                    abs(reveal),
                    Modifier.align(if (archive) Alignment.CenterEnd else Alignment.CenterStart),
                ) { act(archive, slideOut = true) }
            }
        }
        Box(
            Modifier.offset { IntOffset(-reveal.roundToInt(), 0) }.draggable(
                rememberDraggableState { delta ->
                    moved += delta
                    reveal = rules.reveal(start, moved, width.toFloat(), canMark)
                },
                Orientation.Horizontal,
                onDragStarted = {
                    start = reveal
                    moved = 0f
                    if (openRow.value != key) openRow.value = null
                },
                onDragStopped = { velocity ->
                    when (rules.settle(reveal, width.toFloat(), velocity)) {
                        SwipeEnd.Commit -> act(archive = reveal > 0, slideOut = true)
                        SwipeEnd.Open -> {
                            openRow.value = key
                            slideTo(if (reveal > 0) actionWidth else -actionWidth)
                        }
                        SwipeEnd.Closed -> {
                            openRow.value = null
                            slideTo(0f)
                        }
                    }
                },
            ),
        ) { content(cardShape(reveal)) }
    }
}

private val ArchiveSideStraight = CardShape.copy(topEnd = CornerSize(0.dp), bottomEnd = CornerSize(0.dp))
private val MarkSideStraight = CardShape.copy(topStart = CornerSize(0.dp), bottomStart = CornerSize(0.dp))

/** Round corners next to the button would leave gaps between it and the card. */
private fun cardShape(reveal: Float): Shape = when {
    reveal > 0f -> ArchiveSideStraight
    reveal < 0f -> MarkSideStraight
    else -> CardShape
}

@Composable
private fun SwipeButton(icon: ImageVector, label: String, color: Color, width: Float, modifier: Modifier, onClick: () -> Unit) {
    val shown = with(LocalDensity.current) { width.toDp() }
    Column(
        modifier.width(shown).fillMaxHeight().background(color).clickable(onClick = onClick),
        Arrangement.Center,
        Alignment.CenterHorizontally,
    ) {
        Icon(icon, null, Modifier.size(20.dp), Creso.colors.on(color))
        Text(label, color = Creso.colors.on(color), style = MaterialTheme.typography.labelMedium, maxLines = 1)
    }
}
