package dev.creso.edit.session

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.creso.edit.api.SetupProposal

/** Setup changes an agent proposes, and which of them the user wants. */
class SetupChoice(val proposal: SetupProposal) {
    /** Positions in the proposal. */
    var checked by mutableStateOf(
        proposal.changes.indices.filterTo(mutableSetOf()) { proposal.changes[it].checked && canCheck(it) }.toSet(),
    )
        private set

    /** The answer is on its way, or the computer took it. */
    var sending by mutableStateOf(false)
        internal set

    val count: Int get() = checked.size

    fun canCheck(index: Int): Boolean = proposal.changes.getOrNull(index)?.onComputer == false

    fun toggle(index: Int) {
        if (canCheck(index) && !sending) checked = if (index in checked) checked - index else checked + index
    }
}
