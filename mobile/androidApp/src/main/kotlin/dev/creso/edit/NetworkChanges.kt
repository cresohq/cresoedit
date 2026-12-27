package dev.creso.edit

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.callbackFlow

/** Emits when connections of this app start to use another network, for example Wi-Fi again. */
fun networkChanges(context: Context): Flow<Unit> = callbackFlow {
    val connectivity = context.getSystemService(ConnectivityManager::class.java)
    val callback = object : ConnectivityManager.NetworkCallback() {
        // The system reports the current network first, which is no change.
        private var current: Network? = connectivity.activeNetwork

        override fun onAvailable(network: Network) {
            if (network != current) trySend(Unit)
            current = network
        }

        override fun onLost(network: Network) {
            current = null
        }
    }
    connectivity.registerDefaultNetworkCallback(callback)
    awaitClose { connectivity.unregisterNetworkCallback(callback) }
}
