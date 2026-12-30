package dev.creso.edit.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TimePicker
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.material3.rememberTimePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import dev.creso.edit.api.RoutineDetails
import dev.creso.edit.logic.CustomSchedule
import dev.creso.edit.logic.EndKind
import dev.creso.edit.logic.Repeat
import dev.creso.edit.logic.RepeatUnit
import dev.creso.edit.logic.RoutineDraft
import kotlinx.datetime.DayOfWeek
import kotlinx.datetime.LocalDate
import kotlinx.datetime.LocalTime

private const val DAY_MILLIS = 24 * 60 * 60 * 1000L

/** When the routine runs. */
@Composable
internal fun ScheduleFields(draft: RoutineDraft, details: RoutineDetails, edit: EditRoutine) {
    val times = LocalApp.current.times
    ChoiceRow("Repeat", Repeat.entries.map { Choice(it, draft.label(it)) }, { it == draft.repeat }) { edit { pick(it) } }
    TimeField(draft.time) { edit { copy(time = it) } }
    val zone = remember(times, details) { times.otherZone(details.timeZone, details.utcOffsetSecs) }
    if (zone != null) {
        Muted("Time and dates are those of the computer ($zone), not of this ${LocalApp.current.platform.device.word}. Today is ${times.date(draft.today)} there.")
    }
    if (draft.repeat == Repeat.Custom) CustomFields(draft.custom) { change -> edit { copy(custom = custom.change()) } }
}

@Composable
private fun CustomFields(custom: CustomSchedule, edit: (CustomSchedule.() -> CustomSchedule) -> Unit) {
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.Bottom) {
        Column(Modifier.weight(1f)) { NumberField("Repeat every", custom.every) { edit { copy(every = it) } } }
        Column(Modifier.weight(1f)) {
            Select("Unit", RepeatUnit.entries.map { Choice(it, it.id) }, custom.unit, { edit { copy(unit = it) } })
        }
    }
    if (custom.unit == RepeatUnit.Weeks) {
        val days = DayOfWeek.entries.map { Choice(it, it.name.take(3).lowercase().replaceFirstChar(Char::uppercase)) }
        ChoiceRow("On", days, { it in custom.weekdays }) { edit { toggle(it) } }
    }
    if (custom.unit == RepeatUnit.Months) {
        NumberField("Day of the month", custom.monthDay) { edit { copy(monthDay = it) } }
        Muted("Short months: their last day.")
    }
    DateField("Starts", custom.start) { edit { copy(start = it) } }
    val ends = listOf(Choice(EndKind.Never, "Never"), Choice(EndKind.On, "On a date"), Choice(EndKind.After, "After N runs"))
    ChoiceRow("Ends", ends, { it == custom.ends }) { edit { copy(ends = it) } }
    if (custom.ends == EndKind.On) DateField("End date", custom.endDate) { edit { copy(endDate = it) } }
    if (custom.ends == EndKind.After) NumberField("Runs", custom.endRuns) { edit { copy(endRuns = it) } }
}

/** Buttons next to each other, of which one or several are chosen. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun <T> ChoiceRow(label: String, choices: List<Choice<T>>, isChosen: (T) -> Boolean, onPick: (T) -> Unit) {
    Column {
        Heading(label)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            for (choice in choices) {
                FilterChip(
                    selected = isChosen(choice.value),
                    onClick = { onPick(choice.value) },
                    label = { Text(choice.label) },
                    modifier = Modifier.heightIn(min = 40.dp),
                    colors = FilterChipDefaults.filterChipColors(
                        labelColor = Creso.colors.text,
                        selectedContainerColor = Creso.colors.accent.soft(),
                        selectedLabelColor = Creso.colors.accent,
                    ),
                )
            }
        }
    }
}

@Composable
private fun NumberField(label: String, value: String, onChange: (String) -> Unit) = OutlinedTextField(
    value, { onChange(it.take(6)) }, Modifier.fillMaxWidth(), label = { Text(label) }, singleLine = true,
    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
)

/** A field that opens a picker. */
@Composable
private fun PickField(label: String, value: String, onOpen: () -> Unit) = Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
    Heading(label)
    QuietAction(value, onOpen, Modifier.fillMaxWidth().heightIn(min = 48.dp), description = "$label: $value")
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun TimeField(time: LocalTime, onPick: (LocalTime) -> Unit) {
    val app = LocalApp.current
    var picking by remember { mutableStateOf(false) }
    PickField("At", app.times.clock(time)) { picking = true }
    if (!picking) return
    val state = rememberTimePickerState(time.hour, time.minute, app.platform.uses24HourClock())
    AlertDialog(
        onDismissRequest = { picking = false },
        title = { Text("Run the routine at") },
        text = { TimePicker(state) },
        confirmButton = {
            FilledAction("Set Time", {
                picking = false
                onPick(LocalTime(state.hour, state.minute))
            })
        },
        dismissButton = { QuietAction("Cancel", { picking = false }) },
        containerColor = Creso.colors.surface,
    )
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun DateField(label: String, date: LocalDate, onPick: (LocalDate) -> Unit) {
    var picking by remember { mutableStateOf(false) }
    PickField(label, LocalApp.current.times.date(date)) { picking = true }
    if (!picking) return
    // The picker counts in UTC, whatever the time zone of the phone is.
    val state = rememberDatePickerState(date.toEpochDays() * DAY_MILLIS)
    DatePickerDialog(
        onDismissRequest = { picking = false },
        confirmButton = {
            FilledAction("Set Date", {
                picking = false
                state.selectedDateMillis?.let { onPick(LocalDate.fromEpochDays(it / DAY_MILLIS)) }
            })
        },
        dismissButton = { QuietAction("Cancel", { picking = false }) },
    ) { DatePicker(state) }
}
