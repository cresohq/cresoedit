package dev.creso.edit.ios

import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.callbackFlow
import platform.Network.nw_path_get_status
import platform.Network.nw_path_monitor_cancel
import platform.Network.nw_path_monitor_create
import platform.Network.nw_path_monitor_set_queue
import platform.Network.nw_path_monitor_set_update_handler
import platform.Network.nw_path_monitor_start
import platform.Network.nw_path_status_satisfied
import platform.darwin.dispatch_get_main_queue

/** Emits when the phone got onto a network or changed to another one. */
internal fun networkChanges(): Flow<Unit> = callbackFlow {
    val monitor = nw_path_monitor_create()
    // The system reports the current state first, which is no change.
    var isFirst = true
    nw_path_monitor_set_update_handler(monitor) { path ->
        if (!isFirst && nw_path_get_status(path) == nw_path_status_satisfied) trySend(Unit)
        isFirst = false
    }
    nw_path_monitor_set_queue(monitor, dispatch_get_main_queue())
    nw_path_monitor_start(monitor)
    awaitClose { nw_path_monitor_cancel(monitor) }
}
