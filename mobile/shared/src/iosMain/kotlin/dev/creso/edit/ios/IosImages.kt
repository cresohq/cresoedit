package dev.creso.edit.ios

import androidx.compose.ui.graphics.ImageBitmap
import dev.creso.edit.logic.AttachedImage
import dev.creso.edit.platform.Images
import dev.creso.edit.platform.PickedImages
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.IO
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import platform.Foundation.NSData
import platform.Foundation.NSItemProvider
import platform.PhotosUI.PHPickerConfiguration
import platform.PhotosUI.PHPickerConfigurationAssetRepresentationModeCurrent
import platform.PhotosUI.PHPickerFilter
import platform.PhotosUI.PHPickerResult
import platform.PhotosUI.PHPickerViewController
import platform.PhotosUI.PHPickerViewControllerDelegateProtocol
import platform.UIKit.UIAdaptivePresentationControllerDelegateProtocol
import platform.UIKit.UIImage
import platform.UIKit.UIImageJPEGRepresentation
import platform.UIKit.UIImagePickerController
import platform.UIKit.UIImagePickerControllerDelegateProtocol
import platform.UIKit.UIImagePickerControllerOriginalImage
import platform.UIKit.UIImagePickerControllerSourceType
import platform.UIKit.UIModalPresentationFullScreen
import platform.UIKit.UINavigationControllerDelegateProtocol
import platform.UIKit.UIPresentationController
import platform.UIKit.UIViewController
import platform.UIKit.presentationController
import platform.UniformTypeIdentifiers.UTTypeImage
import platform.darwin.NSObject
import kotlin.coroutines.resume

/** Photos from the system's picker, which needs no permission, and from the camera. */
class IosImages(private val screen: TopScreen) : Images {
    private val oneAtATime = Mutex()

    override suspend fun pick(limit: Int): PickedImages = oneAtATime.withLock {
        val configuration = PHPickerConfiguration().apply {
            selectionLimit = limit.toLong()
            filter = PHPickerFilter.imagesFilter
            // ImageIO reads every format itself; converting here would only take longer.
            preferredAssetRepresentationMode = PHPickerConfigurationAssetRepresentationModeCurrent
        }
        val answer = PickerAnswer()
        val picker = PHPickerViewController(configuration).apply { delegate = answer }
        val chosen = show(picker, answer, answer.chosen) ?: return PickedImages(emptyList())
        prepare(chosen.map { load(it.itemProvider) })
    }

    override suspend fun takePhoto(): PickedImages = oneAtATime.withLock {
        val camera = UIImagePickerControllerSourceType.UIImagePickerControllerSourceTypeCamera
        if (!UIImagePickerController.isSourceTypeAvailable(camera)) {
            return PickedImages(emptyList(), "The camera cannot be used.")
        }
        if (!requestCamera()) {
            return PickedImages(emptyList(), "Allow the camera for CresoEdit in the system settings to take photos.")
        }
        val answer = CameraAnswer()
        val picker = UIImagePickerController().apply {
            sourceType = camera
            delegate = answer
            modalPresentationStyle = UIModalPresentationFullScreen
        }
        val photo = show(picker, answer, answer.photo) ?: return PickedImages(emptyList())
        prepare(listOf(withContext(Dispatchers.IO) { UIImageJPEGRepresentation(photo, 1.0) }))
    }

    /** Opens [picker] and waits until [result] is there. [delegate] stays referenced until then. */
    private suspend fun <T> show(picker: UIViewController, delegate: NSObject, result: CompletableDeferred<T?>): T? {
        val top = screen.current ?: return null
        top.presentViewController(picker, animated = true, completion = null)
        picker.presentationController?.delegate = delegate as? UIAdaptivePresentationControllerDelegateProtocol
        try {
            return result.await()
        } finally {
            picker.dismissViewControllerAnimated(true, completion = null)
        }
    }

    private suspend fun load(provider: NSItemProvider): NSData? = suspendCancellableCoroutine { waiting ->
        val progress = provider.loadDataRepresentationForTypeIdentifier(UTTypeImage.identifier) { data, _ -> waiting.resume(data) }
        waiting.invokeOnCancellation { progress.cancel() }
    }

    private suspend fun prepare(pictures: List<NSData?>): PickedImages = withContext(Dispatchers.IO) {
        val images: List<AttachedImage?> = pictures.map { data -> data?.let(Pictures::forUpload) }
        PickedImages(images.filterNotNull(), "An image could not be read.".takeIf { null in images })
    }

    override suspend fun decode(bytes: ByteArray, maxEdge: Int): ImageBitmap? =
        withContext(Dispatchers.Default) { Pictures.bitmap(bytes.toNSData(), maxEdge) }
}

/** Also answers when the user swipes the sheet away. */
private class PickerAnswer :
    NSObject(), PHPickerViewControllerDelegateProtocol, UIAdaptivePresentationControllerDelegateProtocol {
    val chosen = CompletableDeferred<List<PHPickerResult>?>()

    override fun picker(picker: PHPickerViewController, didFinishPicking: List<*>) {
        chosen.complete(didFinishPicking.filterIsInstance<PHPickerResult>())
    }

    override fun presentationControllerDidDismiss(presentationController: UIPresentationController) {
        chosen.complete(null)
    }
}

private class CameraAnswer :
    NSObject(), UIImagePickerControllerDelegateProtocol, UINavigationControllerDelegateProtocol,
    UIAdaptivePresentationControllerDelegateProtocol {
    val photo = CompletableDeferred<UIImage?>()

    override fun imagePickerController(picker: UIImagePickerController, didFinishPickingMediaWithInfo: Map<Any?, *>) {
        photo.complete(didFinishPickingMediaWithInfo[UIImagePickerControllerOriginalImage] as? UIImage)
    }

    override fun imagePickerControllerDidCancel(picker: UIImagePickerController) {
        photo.complete(null)
    }

    override fun presentationControllerDidDismiss(presentationController: UIPresentationController) {
        photo.complete(null)
    }
}
