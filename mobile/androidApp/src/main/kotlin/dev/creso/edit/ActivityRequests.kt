package dev.creso.edit

import android.content.ActivityNotFoundException
import android.net.Uri
import androidx.activity.ComponentActivity
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContract
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia
import dev.creso.edit.logic.ImageLimits
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

/** Asks the user for something outside of the app and waits for the answer. */
class ActivityRequests {
    private val permission = Request<String, Boolean>(ActivityResultContracts.RequestPermission(), false)
    private val image = Request<PickVisualMediaRequest, Uri?>(PickVisualMedia(), null)
    private val images = Request<PickVisualMediaRequest, List<Uri>>(PickSeveral(), emptyList())
    private val photo = Request<Uri, Boolean>(ActivityResultContracts.TakePicture(), false)

    /** Must run in `onCreate`, before the activity starts. */
    fun attach(activity: ComponentActivity) {
        for (request in listOf(permission, image, images, photo)) request.attach(activity)
    }

    suspend fun permission(name: String): Boolean = permission.ask(name)

    suspend fun pickImages(limit: Int): List<Uri> {
        val kind = PickVisualMediaRequest(PickVisualMedia.ImageOnly)
        return if (limit == 1) listOfNotNull(image.ask(kind)) else images.ask(kind).take(limit)
    }

    /** Lets the camera write a photo to [target]. */
    suspend fun takePhoto(target: Uri): Boolean = photo.ask(target)

    private class PickSeveral : ActivityResultContracts.PickMultipleVisualMedia(ImageLimits.MAX_IMAGES)

    private class Request<I, O>(private val contract: ActivityResultContract<I, O>, private val none: O) {
        private val oneAtATime = Mutex()
        private var launcher: ActivityResultLauncher<I>? = null
        private var answer: CompletableDeferred<O>? = null

        fun attach(activity: ComponentActivity) {
            launcher = activity.registerForActivityResult(contract) { result ->
                // Whoever waits may ask the next question right away, so make room for it first.
                val waiting = answer
                answer = null
                waiting?.complete(result)
            }
        }

        suspend fun ask(input: I): O = oneAtATime.withLock {
            val current = CompletableDeferred<O>()
            answer = current
            try {
                (launcher ?: return none).launch(input)
            } catch (_: ActivityNotFoundException) {
                return none
            }
            current.await()
        }
    }
}
