package dev.creso.edit

import android.os.Bundle
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputConnectionWrapper
import android.view.inputmethod.InputContentInfo
import androidx.compose.foundation.text.contextmenu.builder.item
import androidx.compose.foundation.text.contextmenu.data.TextContextMenuKeys
import androidx.compose.foundation.text.contextmenu.modifier.appendTextContextMenuComponents
import androidx.compose.foundation.text.contextmenu.modifier.filterTextContextMenuComponents
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.InterceptPlatformTextInput
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.platform.PlatformTextInputInterceptor
import androidx.compose.ui.platform.PlatformTextInputMethodRequest
import dev.creso.edit.platform.PickedImages

/**
 * Lets the text [field] take pictures without changing anything about how it takes text. Compose has
 * `Modifier.contentReceiver` for this, but only for fields with a `TextFieldState`, which type
 * differently, and not on iOS.
 */
@Composable
fun ImagePasteTarget(
    images: AndroidImages,
    onImages: (read: suspend () -> PickedImages) -> Unit,
    field: @Composable (Modifier) -> Unit,
) {
    val attach by rememberUpdatedState(onImages)
    val keyboard = remember(images) {
        PlatformTextInputInterceptor { request, next ->
            next.startInputMethod(
                PlatformTextInputMethodRequest { editor ->
                    val connection = request.createInputConnection(editor)
                    editor.contentMimeTypes = arrayOf(ANY_IMAGE)
                    ImageConnection(connection) { content -> attach { images.read(content) } }
                },
            )
        }
    }
    val paste = LocalResources.current.getString(android.R.string.paste)
    val menu = remember(images, paste) {
        Modifier.appendTextContextMenuComponents {
            if (!images.clipboard().pastesImage) return@appendTextContextMenuComponents
            item(PasteImageKey, paste) {
                attach(images::paste)
                close()
            }
        }.filterTextContextMenuComponents { item ->
            // Compose's own Paste takes text only, but also shows for the address of an image.
            item.key != TextContextMenuKeys.PasteKey || !images.clipboard().pastesImage
        }
    }
    InterceptPlatformTextInput(keyboard) { field(menu) }
}

private data object PasteImageKey

/** Passes everything on to the field, except for pictures. */
private class ImageConnection(
    field: InputConnection,
    private val onImage: (InputContentInfo) -> Unit,
) : InputConnectionWrapper(field, false) {
    override fun commitContent(content: InputContentInfo, flags: Int, options: Bundle?): Boolean {
        if (!content.description.hasMimeType(ANY_IMAGE)) return super.commitContent(content, flags, options)
        if (flags and InputConnection.INPUT_CONTENT_GRANT_READ_URI_PERMISSION != 0) {
            try {
                content.requestPermission()
            } catch (_: RuntimeException) {
                // Reading fails then as well, and tells the user.
            }
        }
        onImage(content)
        return true
    }
}

private const val ANY_IMAGE = "image/*"
