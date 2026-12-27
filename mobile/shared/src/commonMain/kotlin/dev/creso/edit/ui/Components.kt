package dev.creso.edit.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp

val CardShape = RoundedCornerShape(14.dp)
private val ButtonPadding = PaddingValues(horizontal = 14.dp, vertical = 8.dp)

/** A filled button; [color] is the accent unless the action is dangerous or approving. */
@Composable
fun FilledAction(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    color: Color = Creso.colors.accent,
    icon: ImageVector? = null,
) {
    Button(
        onClick = onClick,
        modifier = modifier,
        enabled = enabled,
        shape = RoundedCornerShape(10.dp),
        colors = ButtonDefaults.buttonColors(containerColor = color, contentColor = Creso.colors.on(color)),
        contentPadding = ButtonPadding,
    ) { ActionLabel(text, icon) }
}

@Composable
fun QuietAction(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    icon: ImageVector? = null,
    description: String? = null,
) {
    OutlinedButton(
        onClick = onClick,
        modifier = if (description == null) modifier else modifier.semantics { contentDescription = description },
        enabled = enabled,
        shape = RoundedCornerShape(10.dp),
        border = BorderStroke(1.dp, Creso.colors.border),
        colors = ButtonDefaults.outlinedButtonColors(contentColor = Creso.colors.text),
        contentPadding = ButtonPadding,
    ) { ActionLabel(text, icon) }
}

@Composable
private fun RowScope.ActionLabel(text: String, icon: ImageVector?) {
    if (icon != null) {
        Icon(icon, null, Modifier.size(18.dp))
        Spacer(Modifier.width(8.dp))
    }
    Text(text, textAlign = TextAlign.Center)
}

@Composable
fun IconAction(
    icon: ImageVector,
    label: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    tint: Color = Creso.colors.text,
) {
    IconButton(onClick, modifier, enabled) {
        Icon(icon, label, Modifier.size(22.dp), if (enabled) tint else tint.copy(alpha = 0.4f))
    }
}

/** A small label, for example a provider or a model. */
@Composable
fun Chip(text: String, modifier: Modifier = Modifier, color: Color = Creso.colors.muted, background: Color = Creso.colors.elevated) {
    Text(
        text,
        modifier.clip(RoundedCornerShape(6.dp)).background(background).padding(horizontal = 7.dp, vertical = 2.dp),
        color = color,
        style = MaterialTheme.typography.labelMedium,
        maxLines = 1,
        overflow = TextOverflow.Ellipsis,
    )
}

@Composable
fun Badge(text: String, color: Color, modifier: Modifier = Modifier) = Chip(text, modifier, color, color.soft())

@Composable
fun Dot(color: Color, modifier: Modifier = Modifier, size: Int = 8) {
    Box(modifier.size(size.dp).clip(CircleShape).background(color))
}

@Composable
fun Muted(text: String, modifier: Modifier = Modifier, maxLines: Int = Int.MAX_VALUE) {
    Text(
        text, modifier,
        color = Creso.colors.muted,
        style = MaterialTheme.typography.bodySmall,
        maxLines = maxLines,
        overflow = TextOverflow.Ellipsis,
    )
}

@Composable
fun Heading(text: String, modifier: Modifier = Modifier) {
    Text(
        text, modifier.semantics { heading() },
        color = Creso.colors.muted,
        style = MaterialTheme.typography.labelLarge,
        fontWeight = FontWeight.SemiBold,
    )
}

@Composable
fun EmptyState(text: String, modifier: Modifier = Modifier) {
    Text(
        text, modifier.fillMaxWidth().padding(24.dp),
        color = Creso.colors.muted,
        style = MaterialTheme.typography.bodyMedium,
        textAlign = TextAlign.Center,
    )
}

/** An error or warning; read out when it appears. */
@Composable
fun Banner(text: String, modifier: Modifier = Modifier, color: Color = Creso.colors.danger, actions: @Composable RowScope.() -> Unit = {}) {
    Row(
        modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp)).background(color.soft())
            .padding(horizontal = 12.dp, vertical = 8.dp).semantics { liveRegion = LiveRegionMode.Polite },
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(text, Modifier.weight(1f), Creso.colors.text, style = MaterialTheme.typography.bodyMedium)
        actions()
    }
}

@Composable
fun Card(modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) {
    Column(
        modifier.fillMaxWidth().clip(CardShape).background(Creso.colors.surface)
            .border(1.dp, Creso.colors.border, CardShape).padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
        content = content,
    )
}

/** A sheet from the bottom of the screen; closes by swipe, back gesture, or its button. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun Sheet(
    title: String,
    onClose: () -> Unit,
    subtitle: String? = null,
    actions: @Composable RowScope.() -> Unit = {},
    footer: @Composable ColumnScope.() -> Unit = {},
    content: @Composable ColumnScope.() -> Unit,
) {
    ModalBottomSheet(
        onDismissRequest = onClose,
        sheetState = rememberBottomSheetState(SheetValue.Hidden, setOf(SheetValue.Hidden, SheetValue.Expanded)),
        containerColor = Creso.colors.surface,
        contentColor = Creso.colors.text,
        dragHandle = null,
    ) {
        val navigator = LocalNavigator.current
        DisposableEffect(Unit) {
            navigator.sheets += 1
            onDispose { navigator.sheets -= 1 }
        }
        Column(Modifier.closesKeyboard().padding(horizontal = 16.dp).padding(top = 8.dp, bottom = 16.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text(title, Modifier.semantics { heading() }, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                    if (subtitle != null) Muted(subtitle)
                }
                actions()
                IconAction(Icons.Close, "Close", onClose)
            }
            ToastList(LocalApp.current.toasts, Modifier.align(Alignment.CenterHorizontally))
            Column(
                Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()).padding(vertical = 8.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
                content = content,
            )
            footer()
        }
    }
}

/** One entry of a [Select]. */
data class Choice<T>(val value: T, val label: String)

/** A labeled field that opens a menu. */
@Composable
fun <T> Select(label: String, choices: List<Choice<T>>, selected: T, onSelect: (T) -> Unit, hint: String? = null) {
    var open by remember { mutableStateOf(false) }
    val current = choices.find { it.value == selected }?.label ?: "Default"
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Heading(label, Modifier.clearAndSetSemantics {})
        Box {
            Row(
                Modifier.fillMaxWidth().heightIn(min = 48.dp).clip(RoundedCornerShape(10.dp)).background(Creso.colors.elevated)
                    .border(1.dp, Creso.colors.border, RoundedCornerShape(10.dp))
                    .clickable(onClickLabel = "Change", role = Role.DropdownList) { open = true }
                    .semantics { contentDescription = "$label: $current" }
                    .padding(horizontal = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(current, Modifier.weight(1f).clearAndSetSemantics {}, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Icon(Icons.Down, null, Modifier.size(18.dp), Creso.colors.muted)
            }
            DropdownMenu(open, { open = false }, containerColor = Creso.colors.elevated) {
                for (choice in choices) {
                    DropdownMenuItem(
                        text = { Text(choice.label) },
                        onClick = {
                            open = false
                            if (choice.value != selected) onSelect(choice.value)
                        },
                        trailingIcon = if (choice.value == selected) ({ Icon(Icons.Check, "Selected", Modifier.size(18.dp)) }) else null,
                    )
                }
            }
        }
        if (hint != null) Muted(hint)
    }
}

/** A row that picks one of several things; the current one has a check mark. */
@Composable
fun PickRow(label: String, current: Boolean, onClick: () -> Unit, enabled: Boolean = true) {
    Row(
        Modifier.fillMaxWidth().heightIn(min = 48.dp).clip(RoundedCornerShape(10.dp)).background(Creso.colors.elevated)
            .clickable(enabled, role = Role.RadioButton, onClick = onClick)
            .semantics { this.selected = current }.padding(horizontal = 12.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(label, Modifier.weight(1f), if (enabled) Creso.colors.text else Creso.colors.muted)
        if (current) Icon(Icons.Check, null, Modifier.size(18.dp), Creso.colors.accent)
    }
}
