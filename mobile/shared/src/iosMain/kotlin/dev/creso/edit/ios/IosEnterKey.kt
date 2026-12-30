package dev.creso.edit.ios

import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import dev.creso.edit.platform.EnterKey

/** Compose passes on every key but Enter, so the view controller of the app takes it (`RootViewController`). */
internal class IosEnterKey : EnterKey {
    private var handler: (() -> Unit)? = null
    val isTaken: Boolean get() = handler != null

    fun press() {
        handler?.invoke()
    }

    @Composable
    override fun Handle(enabled: Boolean, onEnter: () -> Unit) {
        if (!enabled) return
        val current by rememberUpdatedState(onEnter)
        DisposableEffect(Unit) {
            val mine = { current() }
            handler = mine
            // Another chat may have taken it before this one is gone.
            onDispose { if (handler === mine) handler = null }
        }
    }
}
