package dev.creso.edit.session

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.creso.edit.logic.ConnectionPath
import dev.creso.edit.platform.RenewedAccess
import dev.creso.edit.platform.SmartConnect
import dev.creso.edit.platform.SmartState
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/** The ways to the computers, in test builds with Smart Connect. Without it, nothing is known and nothing is asked. */
class Ways internal constructor(
    private val smart: SmartConnect?,
    private val scope: CoroutineScope,
    private val onRenewed: suspend (RenewedAccess) -> Unit,
) {
    private var states by mutableStateOf(emptyMap<String, SmartState>())

    /** The ways to addresses the user entered. */
    private val entered = mutableStateMapOf<String, ConnectionPath>()

    /** Counts the networks of this phone: what was found out in an earlier one is worth nothing. */
    private var network = 0

    init {
        if (smart != null) {
            scope.launch { smart.states.collect { states = it } }
            scope.launch { smart.renewed.collect { onRenewed(it) } }
        }
    }

    /** The way to a computer that answers, or `null` while it is not known. */
    internal fun to(computer: Computer): ConnectionPath? =
        if (computer.isSmart) states[computer.address]?.path else entered[computer.address]

    /** Whether only the relay is used, or `null` where there is no choice. */
    fun onlyRelay(computer: Computer): Boolean? = states[computer.address]?.onlyRelay

    fun useOnlyRelay(computer: Computer, onlyRelay: Boolean) {
        smart?.useOnlyRelay(computer.address, onlyRelay)
    }

    /** The computer answered. */
    internal fun answered(computer: Computer) {
        if (smart == null || computer.isSmart || computer.isDemo || computer.address in entered) return
        val asked = network
        scope.launch {
            val path = smart.pathTo(computer.address)
            if (asked == network) entered[computer.address] = path
        }
    }

    internal fun networkChanged() {
        network += 1
        entered.clear()
    }

    /** The computer is not paired any more. */
    internal fun forget(computer: Computer) {
        if (computer.isSmart) smart?.forget(computer.address) else entered.remove(computer.address)
    }
}
