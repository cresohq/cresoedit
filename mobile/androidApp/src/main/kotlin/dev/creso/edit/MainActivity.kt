package dev.creso.edit

import android.content.Intent
import android.graphics.Color
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.LaunchedEffect
import dev.creso.edit.ui.CresoApp
import dev.creso.edit.ui.currentPalette

/** The window of the app. Everything inside it is shared code. */
class MainActivity : ComponentActivity() {
    private val app get() = application as CresoApplication
    private var darkBars = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        app.requests.attach(this)
        // A restored window still has its first intent, whose content was already taken.
        if (savedInstanceState == null) app.receive(intent)
        showSystemBars()
        setContent {
            val dark = currentPalette(app.controller).dark
            LaunchedEffect(dark) {
                darkBars = dark
                showSystemBars()
            }
            CresoApp(app.controller)
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        app.receive(intent)
    }

    /**
     * Draws behind the system bars, with icons that fit the theme of the app instead of the one of
     * the phone. The system asks for the style again after every rotation, so it looks it up.
     */
    private fun showSystemBars() {
        val bars = SystemBarStyle.auto(Color.TRANSPARENT, Color.TRANSPARENT) { darkBars }
        enableEdgeToEdge(bars, bars)
    }

    override fun onStart() {
        super.onStart()
        app.controller.visibilityChanged(true)
    }

    override fun onStop() {
        app.controller.visibilityChanged(false)
        super.onStop()
    }
}
